//! Plays: how long a menu bar the size of Plays' takes to set, and to tell
//! it needn't be, the same as the one set. On macOS, in a running app, as
//! AppKit sets menus on the main thread alone:
//!
//!     cargo bench -p gpui --bench menus
//!
//! Each case's median and mean of 200 runs.

fn main() {
    #[cfg(target_os = "macos")]
    mac::run();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::time::{Duration, Instant};

    use gpui::{App, Application, KeyBinding, Menu, MenuItem};

    /// A command, as Plays' one action carries one.
    #[derive(Clone, PartialEq, Debug, gpui::Action)]
    #[action(namespace = bench, no_json)]
    struct Run(String);

    const RUNS: usize = 200;
    /// Runs timed together where one is too quick to time alone.
    const BATCH: usize = 100;

    /// Ten menus of 14 items, a separator and a submenu of five, one
    /// checked as `checked` says: 210 items.
    fn menu_bar(checked: bool) -> Vec<Menu> {
        (0..10)
            .map(|menu| Menu {
                name: format!("Menu {menu}").into(),
                items: (0..14)
                    .map(|item| {
                        MenuItem::action(
                            format!("Item {item}"),
                            Run(format!("menu{menu}.item{item}")),
                        )
                        .checked(checked && menu == 0 && item == 0)
                    })
                    .chain([
                        MenuItem::separator(),
                        MenuItem::submenu(Menu {
                            name: "More".into(),
                            items: (0..5)
                                .map(|item| {
                                    MenuItem::action(
                                        format!("More {item}"),
                                        Run(format!("menu{menu}.more{item}")),
                                    )
                                })
                                .collect(),
                        }),
                    ])
                    .collect(),
            })
            .collect()
    }

    /// The median and mean of `runs` times, each `per` runs.
    fn report(name: &str, mut runs: Vec<Duration>, per: usize) {
        runs.sort();
        let median = runs[runs.len() / 2] / per as u32;
        let mean = runs.iter().sum::<Duration>() / (runs.len() * per) as u32;
        println!("{name:<8} median {median:>10.2?}   mean {mean:>10.2?}");
    }

    /// Time `run` `RUNS` times, each with what `ready` makes first.
    fn time<T>(mut ready: impl FnMut() -> T, mut run: impl FnMut(T)) -> Vec<Duration> {
        (0..RUNS)
            .map(|_| {
                let input = ready();
                let start = Instant::now();
                run(input);
                start.elapsed()
            })
            .collect()
    }

    fn bench(cx: &mut App) {
        // Keys for some, as Plays' items show theirs.
        cx.bind_keys((0..10).map(|menu| {
            KeyBinding::new(
                &format!("cmd-{menu}"),
                Run(format!("menu{menu}.item0")),
                None,
            )
        }));
        let mut checked = false;
        let set = time(
            || {
                checked = !checked;
                menu_bar(checked)
            },
            |menus| cx.set_menus(menus),
        );
        report("set", set, 1);

        let same = time(|| menu_bar(checked), |menus| cx.set_menus(menus));
        report("same", same, 1);

        let (one, other) = (menu_bar(true), menu_bar(true));
        let compare = time(
            || (),
            |()| {
                for _ in 0..BATCH {
                    assert!(std::hint::black_box(&one) == std::hint::black_box(&other));
                }
            },
        );
        report("compare", compare, BATCH);

        let clone = time(
            || (),
            |()| {
                for _ in 0..BATCH {
                    std::hint::black_box(one.clone());
                }
            },
        );
        report("copy", clone, BATCH);
    }

    pub fn run() {
        Application::new().run(|cx| {
            bench(cx);
            cx.quit();
        });
    }
}
