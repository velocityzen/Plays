use super::*;

/// A sample `at` seconds after `start`, with `ahead` loaded ahead.
fn sample(start: Instant, at: f64, ahead: f64) -> Sample {
    Sample {
        at: start + Duration::from_secs_f64(at),
        throughput: None,
        limit: None,
        cut: false,
        ahead,
        version: None,
        bandwidth: None,
    }
}

#[test]
fn samples_of_the_last_two_minutes_are_kept() {
    let start = Instant::now();
    let mut history = History::default();
    for at in 0..=200 {
        history.record(sample(start, f64::from(at), 0.0));
    }
    let samples = history.samples();
    assert_eq!(samples.len(), 121);
    assert_eq!(samples.front().unwrap().at, start + Duration::from_secs(80));
    assert_eq!(samples.back().unwrap().at, start + Duration::from_secs(200));
    // A sample that went back in time lets go of none.
    history.record(sample(start, 10.0, 0.0));
    assert_eq!(history.samples().len(), 122);
}

#[test]
fn scales_fit_the_largest_value() {
    assert_eq!(top(0.0), 1.0);
    assert_eq!(top(-3.0), 1.0);
    assert_eq!(top(f64::NAN), 1.0);
    assert_eq!(top(f64::INFINITY), 1.0);
    assert_eq!(top(1.0), 1.0);
    assert_eq!(top(1.2), 2.0);
    assert_eq!(top(2.0), 2.0);
    assert_eq!(top(3.7), 5.0);
    assert_eq!(top(5.1), 10.0);
    assert_eq!(top(0.03), 0.05);
    assert_eq!(top(23.0), 50.0);
    assert_eq!(top(8_300_000.0), 10_000_000.0);
    assert_eq!(top(1_000_000.0), 1_000_000.0);
    // At or above the largest, and less than 2.5 times it.
    for largest in [0.7, 1.9, 4.99, 9.5, 12.0, 199.0, 31_415.0, 9e9] {
        let top = top(largest);
        assert!(top >= largest && top < 2.5 * largest, "{largest}: {top}");
    }
}

#[test]
fn each_graph_fits_the_largest_value_it_shows() {
    let start = Instant::now();
    let mut history = History::default();
    let mut first = sample(start, 0.0, 12.0);
    first.throughput = Some(3_100_000.0);
    first.limit = Some(4_000_000.0);
    first.bandwidth = Some(1_500_000.0);
    let mut second = sample(start, 1.0, 23.0);
    second.throughput = Some(7_300_000.0);
    second.bandwidth = Some(2_400_000.0);
    history.record(first);
    history.record(second);
    let [throughput, ahead, version] = history.graphs(start + Duration::from_secs(1));
    assert_eq!(throughput.top, 10_000_000.0);
    assert_eq!(throughput.now, "7.3 Mbit/s");
    assert_eq!(ahead.top, 50.0);
    assert_eq!(ahead.now, "23.0 s");
    assert_eq!(ahead.said_top, "50.0 s");
    assert_eq!(version.top, 5_000_000.0);
    assert_eq!(version.said_top, "5.0 Mbit/s");
    assert_eq!(version.height_of(2_400_000.0), 0.48);
    // The limit is shown, and fitted, beside what's measured.
    let mut limited = sample(start, 2.0, 23.0);
    limited.throughput = Some(1_000_000.0);
    limited.limit = Some(12_000_000.0);
    history.record(limited);
    let [throughput, ..] = history.graphs(start + Duration::from_secs(2));
    assert_eq!(throughput.top, 20_000_000.0);
    assert_eq!(throughput.now, "1.0 Mbit/s, limit 12.0 Mbit/s");
    assert_eq!(throughput.height_of(30_000_000.0), 1.0);
    assert_eq!(throughput.height_of(-1.0), 0.0);
}

#[test]
fn what_is_gone_is_not_fitted() {
    let start = Instant::now();
    let mut history = History::default();
    let mut high = sample(start, 0.0, 30.0);
    high.bandwidth = Some(20_000_000.0);
    history.record(high);
    let mut low = sample(start, 121.0, 3.0);
    low.bandwidth = Some(1_000_000.0);
    history.record(low);
    let [_, ahead, version] = history.graphs(start + Duration::from_secs(121));
    assert_eq!(ahead.top, 5.0);
    assert_eq!(version.top, 1_000_000.0);
}

#[test]
fn nothing_measured_has_a_scale_of_one() {
    let start = Instant::now();
    let mut history = History::default();
    history.record(sample(start, 0.0, 0.0));
    let [throughput, ahead, version] = history.graphs(start);
    assert_eq!((throughput.top, ahead.top, version.top), (1.0, 1.0, 1.0));
    assert_eq!(throughput.now, "");
    assert_eq!(version.now, "");
}

#[test]
fn moves_between_versions_and_cuts_are_marked() {
    let start = Instant::now();
    let mut history = History::default();
    let steps = [
        (Some(0), false),
        (Some(0), false),
        (Some(2), false),
        (None, true),
        (Some(2), true),
        (Some(1), false),
        (Some(1), true),
    ];
    for (at, (version, cut)) in steps.into_iter().enumerate() {
        let mut taken = sample(start, at as f64, 0.0);
        taken.version = version;
        taken.cut = cut;
        history.record(taken);
    }
    let at = |seconds: u64| start + Duration::from_secs(seconds);
    assert_eq!(
        history.moves(),
        vec![
            Move {
                at: at(2),
                from: 0,
                to: 2
            },
            Move {
                at: at(5),
                from: 2,
                to: 1
            },
        ],
        "none to or from no version"
    );
    assert_eq!(
        history.cuts(),
        vec![(at(3), Some(at(5))), (at(6), None)],
        "the last still cut"
    );
    let none = History::default();
    assert!(none.moves().is_empty() && none.cuts().is_empty());
}

/// Each graph places its values, its moves and its cuts by how long ago
/// they were.
#[test]
fn marks_are_placed_by_how_long_ago_they_were() {
    let start = Instant::now();
    let mut history = History::default();
    for (at, version, cut) in [(0, 0, false), (10, 1, true), (20, 1, false), (30, 1, true)] {
        let mut taken = sample(start, f64::from(at), 1.0);
        taken.version = Some(version);
        taken.cut = cut;
        history.record(taken);
    }
    let now = start + Duration::from_secs(40);
    let secs = Duration::from_secs;
    for graph in history.graphs(now) {
        assert_eq!(graph.moves, vec![secs(30)], "{}", graph.title);
        assert_eq!(
            graph.cuts,
            vec![(secs(30), secs(20)), (secs(10), secs(0))],
            "the last till now"
        );
    }
    let [_, ahead, _] = history.graphs(now);
    let [line] = &ahead.lines[..] else {
        panic!("one line");
    };
    assert_eq!(
        line.ago,
        vec![
            (secs(40), Some(1.0)),
            (secs(30), Some(1.0)),
            (secs(20), Some(1.0)),
            (secs(10), Some(1.0)),
        ]
    );
}

/// A graph's drawn in its theme's colors, light or dark: a limit in the
/// dim color, other lines in the accent, where the network was cut in the
/// color of what's wrong, faint, and a move between versions in the
/// text's color.
#[gpui::test]
fn a_graph_is_drawn_in_its_theme_s_colors(cx: &mut gpui::TestAppContext) {
    use ui::theme::{Look, Theme, ThemeMode};
    cx.update(crate::window::set_up);
    let cx = cx.add_empty_window();
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = cx.update(|window, cx| {
            Look {
                mode,
                ..Look::default()
            }
            .set(cx);
            Theme::get(window, cx)
        });
        let inks = Inks::of(&theme);
        assert_eq!(inks.line(&Line::limit(Vec::new())), theme.text_muted);
        assert_eq!(inks.line(&Line::of(Vec::new())), theme.accent);
        assert_eq!(inks.cut, theme.danger.opacity(0.25));
        assert_eq!(inks.moved, theme.text);
    }
}

/// What draws the graphs of a history at a moment.
struct Drawn {
    graphs: [Graph; 3],
}

impl gpui::Render for Drawn {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let theme = Theme::get(window, cx);
        div()
            .w(px(320.))
            .children(self.graphs.clone().map(|graph| graph.view(&theme)))
    }
}

/// A limit's line drawn from a lone point, then a gap, then a run: a
/// sample taken while the speed's slider passed a limit, the limits before
/// it gone with time. It's drawn, the lone point as nothing.
#[gpui::test]
fn a_limit_s_line_from_a_lone_point_is_drawn(cx: &mut gpui::TestAppContext) {
    cx.update(crate::window::set_up);
    let start = Instant::now();
    let mut history = History::default();
    for (at, limit) in [
        (0.0, Some(4_000_000.0)),
        (1.0, None),
        (2.0, Some(2_000_000.0)),
        (3.0, Some(2_000_000.0)),
        (4.0, Some(3_000_000.0)),
    ] {
        let mut sample = sample(start, at, 1.0);
        sample.limit = limit;
        history.record(sample);
    }
    let graphs = history.graphs(start + Duration::from_secs(5));
    let window = cx.add_window(|_, _| Drawn { graphs });
    window.update(cx, |_, window, _| window.refresh()).unwrap();
    cx.run_until_parked();
}

/// What draws the graphs of a history as a group's card holds its rows,
/// `width` wide: each in a block of its own, in a flex column.
struct InCard {
    graphs: [Graph; 3],
    width: f32,
}

impl gpui::Render for InCard {
    fn render(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let theme = Theme::get(window, cx);
        div().w(px(self.width)).flex().flex_col().children(
            self.graphs
                .clone()
                .map(|graph| div().child(graph.view(&theme))),
        )
    }
}

/// Each graph's plot is as wide as its row, in a card as the window holds
/// them: where what it says fits beside its title and its scale's top,
/// and where it wraps, even in a row too narrow for its title and top.
#[gpui::test]
fn each_graph_s_plot_is_as_wide_as_its_row(cx: &mut gpui::TestAppContext) {
    cx.update(crate::window::set_up);
    let start = Instant::now();
    let mut history = History::default();
    for (at, throughput) in [(0.0, 2e9), (1.0, 17.5e6), (2.0, 17.5e6)] {
        let mut sample = sample(start, at, 20.0);
        sample.throughput = Some(throughput);
        sample.limit = Some(34.9e6);
        sample.bandwidth = Some(11.4e6);
        history.record(sample);
    }
    for width in [334.0, 120.0] {
        let graphs = history.graphs(start + Duration::from_secs(3));
        let window = cx.add_window(|_, _| InCard { graphs, width });
        let cx = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        let plot = |cx: &mut gpui::VisualTestContext, title: &str| {
            let selector = format!("graph-{title}").leak();
            cx.debug_bounds(selector).expect(selector)
        };
        for title in ["Throughput", "Ahead", "Version"] {
            let plot = plot(cx, title);
            assert_eq!(plot.size.width, px(width), "{title} in {width} px");
            assert_eq!(plot.size.height, px(HEIGHT), "{title} in {width} px");
        }
        // The throughput's header, from the card's top, wraps: it's taller
        // than the next one's.
        let throughput = plot(cx, "Throughput");
        let ahead = plot(cx, "Ahead");
        let next = ahead.origin.y - throughput.bottom();
        assert!(
            throughput.origin.y > next,
            "{:?} over {next:?}, in {width} px",
            throughput.origin.y
        );
    }
}

/// A line's runs are broken where it has no point; a lone point is none.
#[test]
fn a_line_s_runs_are_broken_where_it_has_no_point() {
    assert_eq!(
        runs([Some(1), None, Some(2), Some(3), None, Some(4)]),
        vec![vec![2, 3]]
    );
    assert_eq!(
        runs([Some(1), Some(2), None, None, Some(3), Some(4), Some(5)]),
        vec![vec![1, 2], vec![3, 4, 5]]
    );
    assert_eq!(runs([Some(1), Some(2)]), vec![vec![1, 2]]);
    assert!(runs([None, Some(1), None]).is_empty());
    assert!(runs::<u8>([]).is_empty());
}
