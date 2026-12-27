//! The command line program of the benchmark. The library of this crate
//! describes how it measures.

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    macos::main()
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("test-screen-bench runs players on macOS only");
    std::process::ExitCode::FAILURE
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;

    use clap::Parser;
    use test_screen_bench::input::wait;
    use test_screen_bench::matching::Matcher;
    use test_screen_bench::metrics;
    use test_screen_bench::plan::{self, Scenario, Speed};
    use test_screen_bench::reference;
    use test_screen_bench::report::{self, Measured, Record};
    use test_screen_bench::run::{self, Bar, Keys, Outcome, Setup};

    /// The number of tries for a run that must be done again.
    const TRIES: usize = 3;
    /// The position in seconds from which a held seek key is assumed to start.
    /// It is after the position where a run pauses the clip.
    const HOLD_FROM: f64 = 5.0;

    /// A video player timed by what its window shows: real input posted to
    /// it, its window captured, each picture matched to the clip's frame.
    #[derive(Parser)]
    #[command(version)]
    struct Args {
        /// The player's executable; each clip is given to it last.
        #[arg(long, required_unless_present = "report")]
        player: Option<PathBuf>,
        /// An argument to give it before the clip.
        #[arg(long = "arg", allow_hyphen_values = true)]
        args: Vec<OsString>,
        /// An environment variable to start it with, as NAME=VALUE.
        #[arg(long = "env", value_parser = env_var)]
        env: Vec<(OsString, OsString)>,
        /// Where its seek bar is: points from the window's left edge to
        /// where it starts, from its right edge to where it ends, and from
        /// its bottom edge up to its middle.
        #[arg(long, value_parser = bar, required_unless_present = "report")]
        bar: Option<Bar>,
        /// The window's size, in points.
        #[arg(long, default_value = "1600x900", value_parser = size)]
        window: (f64, f64),
        /// The key that pauses, as a macOS virtual key code: Space's.
        #[arg(long, default_value_t = 49)]
        pause_key: u16,
        /// The key that seeks forward: →'s.
        #[arg(long, default_value_t = 124)]
        seek_key: u16,
        /// How far it seeks, in seconds, landing on the keyframe at or after
        /// there: holding it is run only on clips it wouldn't seek past the
        /// end of.
        #[arg(long, default_value_t = 5.0)]
        seek_step: f64,
        /// The key that steps a frame forward: .'s.
        #[arg(long, default_value_t = 47)]
        step_key: u16,
        /// The key that steps a frame back: ,'s.
        #[arg(long, default_value_t = 43)]
        back_key: u16,
        /// The key that plays a step faster: ]'s.
        #[arg(long, default_value_t = 30)]
        faster_key: u16,
        /// The key that plays at normal speed: ⌫'s.
        #[arg(long, default_value_t = 51)]
        normal_speed_key: u16,
        /// A speed played at, as SPEED=PRESSES: how many presses of the
        /// faster key take the player there from normal speed. Plays' are
        /// the default.
        #[arg(long = "speed", value_parser = plan::speed, default_values = ["1=0", "2=4", "4=6"])]
        speeds: Vec<Speed>,
        /// What's run, as the tables name it.
        #[arg(long, required_unless_present = "report")]
        label: Option<String>,
        /// The scenarios run, each on every clip.
        #[arg(long = "scenario", value_enum, default_values_t = Scenario::ALL)]
        scenarios: Vec<Scenario>,
        /// How many times each is run; the tables show their medians.
        #[arg(long, default_value_t = 3)]
        repeats: usize,
        /// Where the clips' frames are kept once decoded.
        #[arg(long, default_value = "target/screen-bench")]
        frames: PathBuf,
        /// A file each run's numbers are added to, a line of JSON a run.
        #[arg(long)]
        out: Option<PathBuf>,
        /// A folder each run's pictures and input are kept in, as JSON: what
        /// frame showed when, and what was done when.
        #[arg(long)]
        traces: Option<PathBuf>,
        /// Print the tables of the runs in this file, as `--out` writes
        /// it, and run nothing.
        #[arg(long, exclusive = true)]
        report: Option<PathBuf>,
        /// The clips played.
        #[arg(required_unless_present = "report")]
        clips: Vec<PathBuf>,
    }

    /// Runs the scenarios, or reads earlier results from a file, and prints
    /// the tables.
    pub fn main() -> ExitCode {
        let args = Args::parse();
        let records = match &args.report {
            Some(file) => read(file),
            None => bench(&args),
        };
        match records {
            Ok(records) => {
                println!("\n{}", report::tables(&records));
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("test-screen-bench: {err}");
                ExitCode::FAILURE
            }
        }
    }

    fn bench(args: &Args) -> Result<Vec<Record>, String> {
        let (Some(player), Some(bar), Some(label)) = (&args.player, args.bar, &args.label) else {
            return Err("--player, --bar and --label are needed to run".to_owned());
        };
        test_screen_bench::player::check_permissions()?;
        test_screen_bench::player::check_unlocked()?;
        fs::create_dir_all(&args.frames)
            .map_err(|err| format!("{}: {err}", args.frames.display()))?;
        let setup = Setup {
            program: player.clone(),
            args: args.args.clone(),
            env: args.env.clone(),
            window: args.window,
            bar,
            keys: Keys {
                pause: args.pause_key,
                seek: args.seek_key,
                step: args.step_key,
                back: args.back_key,
                faster: args.faster_key,
                normal_speed: args.normal_speed_key,
            },
            speeds: args.speeds.clone(),
            log: args.frames.join("player.log"),
        };
        let mut records = Vec::new();
        for path in &args.clips {
            eprintln!("{}: reading its frames…", path.display());
            let clip = reference::load(path, &args.frames)?;
            let matcher = Matcher::new(clip.frames.iter().map(|frame| &frame.thumb));
            let name = path
                .file_stem()
                .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
            for &scenario in &args.scenarios {
                if !runs_on(args, path, &clip, scenario) {
                    continue;
                }
                for repeat in 1..=args.repeats {
                    let ran = measured(&setup, path, &clip, &matcher, scenario)?;
                    let measured = measure(scenario, &ran, &clip);
                    let record = Record {
                        label: label.clone(),
                        clip: name.clone(),
                        scenario,
                        repeat,
                        measured,
                    };
                    if let Some(traces) = &args.traces {
                        let file = traces
                            .join(format!("{label}-{name}-{}-{repeat}.json", scenario.name()));
                        let trace = serde_json::json!({
                            "shown": ran.shown,
                            "posted": ran.posted,
                            "samples": ran.samples,
                            "refresh": ran.refresh,
                        });
                        fs::create_dir_all(traces)
                            .and_then(|()| fs::write(&file, trace.to_string()))
                            .map_err(|err| format!("{}: {err}", file.display()))?;
                    }
                    let line = serde_json::to_string(&record).map_err(|err| err.to_string())?;
                    eprintln!("{line}");
                    if let Some(out) = &args.out {
                        append(out, &line)?;
                    }
                    records.push(record);
                }
            }
        }
        Ok(records)
    }

    /// Whether `scenario` can be run on the clip at `path`, saying why not
    /// where it can't, or why it's run only in part.
    fn runs_on(args: &Args, path: &Path, clip: &reference::Clip, scenario: Scenario) -> bool {
        match scenario {
            // Held from a little way in, the key mustn't seek past the end.
            Scenario::HoldSeek
                if clip
                    .skipped_to(HOLD_FROM, args.seek_step, plan::held_presses())
                    .is_none() =>
            {
                eprintln!(
                    "{}: {} skipped: held, the key would seek past its end",
                    path.display(),
                    scenario.name()
                );
                false
            }
            Scenario::Play => {
                let played = plan::stretches(&args.speeds, clip);
                for speed in &args.speeds {
                    if !played.iter().any(|played| played.speed == *speed) {
                        eprintln!(
                            "{}: {}× skipped: too short to play at it for {} s",
                            path.display(),
                            speed.speed,
                            plan::MIN_PLAY_SECONDS
                        );
                    }
                }
                !played.is_empty()
            }
            Scenario::Hover if plan::stretches(&[plan::HOVERED], clip).is_empty() => {
                eprintln!(
                    "{}: {} skipped: too short to play for {} s",
                    path.display(),
                    scenario.name(),
                    plan::MIN_PLAY_SECONDS
                );
                false
            }
            _ => true,
        }
    }

    /// What `ran`, a run of `scenario` on `clip`, measured.
    fn measure(scenario: Scenario, ran: &run::Ran, clip: &reference::Clip) -> Measured {
        match scenario {
            Scenario::Click => {
                Measured::Clicks(metrics::clicks(&ran.shown, &ran.posted, &clip.keyframes()))
            }
            Scenario::Drag => Measured::Drag(metrics::drag(&ran.shown, &ran.posted)),
            Scenario::HoldSeek | Scenario::HoldStep | Scenario::HoldBack => {
                Measured::Hold(metrics::hold(&ran.shown, &ran.posted, &clip.times()))
            }
            Scenario::Play | Scenario::Hover => Measured::Play(metrics::playing(
                &ran.shown,
                &ran.samples,
                clip.frame_rate().unwrap_or(0.0),
                ran.refresh,
            )),
            Scenario::Memory => Measured::Memory(metrics::memory(&ran.samples)),
        }
    }

    /// A run of `scenario`, done again while it has to be, up to `TRIES`
    /// times.
    fn measured(
        setup: &Setup,
        path: &Path,
        clip: &reference::Clip,
        matcher: &Matcher,
        scenario: Scenario,
    ) -> Result<run::Ran, String> {
        let mut why = String::new();
        for _ in 0..TRIES {
            // Locked meanwhile, none of it runs.
            test_screen_bench::player::check_unlocked()?;
            eprintln!("{}: {}…", path.display(), scenario.name());
            match run::once(setup, path, clip, matcher, scenario)? {
                Outcome::Measured(ran) => return Ok(ran),
                Outcome::Redo(reason) => {
                    eprintln!("  again: {reason}");
                    why = reason;
                    wait(5.0);
                }
            }
        }
        Err(format!(
            "{} {} {TRIES} times running: {why}",
            path.display(),
            scenario.name()
        ))
    }

    /// The runs in `file`, a line of JSON a run.
    fn read(file: &Path) -> Result<Vec<Record>, String> {
        let text = fs::read_to_string(file).map_err(|err| format!("{}: {err}", file.display()))?;
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| {
                serde_json::from_str(line).map_err(|err| format!("{}: {err}", file.display()))
            })
            .collect()
    }

    fn append(out: &Path, line: &str) -> Result<(), String> {
        use std::io::Write as _;
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(out)
            .and_then(|mut file| writeln!(file, "{line}"))
            .map_err(|err| format!("{}: {err}", out.display()))
    }

    fn env_var(value: &str) -> Result<(OsString, OsString), String> {
        let (name, value) = value
            .split_once('=')
            .ok_or_else(|| format!("{value} isn't NAME=VALUE"))?;
        Ok((name.into(), value.into()))
    }

    fn bar(value: &str) -> Result<Bar, String> {
        let numbers: Vec<f64> = value
            .split(',')
            .map(|part| {
                part.trim()
                    .parse::<f64>()
                    .map_err(|err| format!("{part}: {err}"))
            })
            .collect::<Result<_, _>>()?;
        match numbers[..] {
            [left, right, above_bottom] => Ok(Bar {
                left,
                right,
                above_bottom,
            }),
            _ => Err(format!("{value} isn't LEFT,RIGHT,ABOVE_BOTTOM")),
        }
    }

    fn size(value: &str) -> Result<(f64, f64), String> {
        let (width, height) = value
            .split_once('x')
            .ok_or_else(|| format!("{value} isn't WIDTHxHEIGHT"))?;
        let parse = |part: &str| part.parse::<f64>().map_err(|err| format!("{part}: {err}"));
        Ok((parse(width)?, parse(height)?))
    }
}
