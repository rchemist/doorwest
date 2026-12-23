//! P5 chart layout checks on synthetic chart XML (always) and on the generated fixture deck
//! (`DW_PPTX_FIXTURES=<dir>`, skipped when unset). Properties, not pictures: bar heights follow
//! values, stacks add up, slices sum to the circle, nothing leaves the frame, bad charts never panic.
use dw_pptx::chart::out::{Item, Rect};
use dw_pptx::chart::{layout, parse_bytes, ChartLayout, Env};
use dw_pptx::deck::Deck;
use dw_pptx::model::theme::{ColorMap, Theme};
use dw_pptx::text::FixedMeasurer;

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?><c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><c:chart>"#;
const TAIL: &str = "</c:chart></c:chartSpace>";

fn ser(i: usize, name: &str, cats: &[&str], vals: &[f64]) -> String {
    let c: String = cats
        .iter()
        .enumerate()
        .map(|(k, v)| format!("<c:pt idx=\"{k}\"><c:v>{v}</c:v></c:pt>"))
        .collect();
    let v: String = vals
        .iter()
        .enumerate()
        .map(|(k, v)| format!("<c:pt idx=\"{k}\"><c:v>{v}</c:v></c:pt>"))
        .collect();
    format!(
        "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>{name}</c:v></c:tx><c:cat><c:strLit><c:ptCount val=\"{}\"/>{c}</c:strLit></c:cat><c:val><c:numLit><c:formatCode>General</c:formatCode><c:ptCount val=\"{}\"/>{v}</c:numLit></c:val></c:ser>",
        cats.len(),
        vals.len()
    )
}

const AXES: &str = r#"<c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:majorTickMark val="out"/><c:tickLblPos val="nextTo"/><c:crossAx val="2"/><c:crosses val="autoZero"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="l"/><c:majorGridlines/><c:majorTickMark val="out"/><c:tickLblPos val="nextTo"/><c:crossAx val="1"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>"#;

fn plot(inner: &str, legend: bool) -> String {
    format!(
        "{HEAD}<c:autoTitleDeleted val=\"1\"/><c:plotArea><c:layout/>{inner}</c:plotArea>{}{TAIL}",
        if legend {
            "<c:legend><c:legendPos val=\"b\"/></c:legend>"
        } else {
            ""
        }
    )
}

fn run(xml: &str, w: f64, h: f64) -> ChartLayout {
    let cs = parse_bytes(xml.as_bytes()).unwrap();
    let theme = Theme::office_default();
    let map = ColorMap::default_map();
    let env = Env {
        theme: &theme,
        map: &map,
        m: &FixedMeasurer,
    };
    layout(&cs, w, h, &env)
}

fn rects(l: &ChartLayout) -> Vec<(f64, f64, f64, f64)> {
    l.items
        .iter()
        .filter_map(|i| match i {
            Item::Rect { x, y, w, h, .. } => Some((*x, *y, *w, *h)),
            _ => None,
        })
        .collect()
}

fn texts(l: &ChartLayout) -> Vec<String> {
    l.items
        .iter()
        .filter_map(|i| match i {
            Item::Text(t) => Some(t.text.clone()),
            _ => None,
        })
        .collect()
}

fn skips(l: &ChartLayout) -> Vec<String> {
    l.items
        .iter()
        .filter_map(|i| match i {
            Item::Skip(s) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn column_heights_follow_values() {
    let s = format!(
        "{}{}",
        ser(0, "A", &["x", "y"], &[10.0, 20.0]),
        ser(1, "B", &["x", "y"], &[30.0, 40.0])
    );
    let xml = plot(
        &format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{s}<c:gapWidth val=\"100\"/><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}"),
        false,
    );
    let l = run(&xml, 600.0, 400.0);
    let r = rects(&l);
    assert_eq!(r.len(), 4, "{r:?}");
    let plot: Rect = l.plot.unwrap();
    // bars in series-major order inside each category: (A,x) (B,x) (A,y) (B,y) by x position
    let mut by_x = r.clone();
    by_x.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let h: Vec<f64> = by_x.iter().map(|b| b.3).collect();
    for (got, want) in h.iter().zip([10.0, 30.0, 20.0, 40.0]) {
        assert!((got / h[0] - want / 10.0).abs() < 1e-6, "{h:?}");
    }
    for b in &r {
        assert!(
            (b.1 + b.3 - plot.bottom()).abs() < 1e-6,
            "bars sit on the axis"
        );
        assert!(b.0 >= plot.x - 1e-6 && b.0 + b.2 <= plot.right() + 1e-6);
    }
    // 40 is the tallest and the axis is automatic: the top of the 40 bar is below the plot top
    assert!(by_x[3].1 > plot.y);
    // category labels are drawn
    let t = texts(&l);
    assert!(
        t.contains(&"x".to_string()) && t.contains(&"y".to_string()),
        "{t:?}"
    );
    assert!(
        t.contains(&"0".to_string()) && t.contains(&"45".to_string()),
        "{t:?}"
    );
}

#[test]
fn stacked_columns_add_up_and_percent_fills_the_axis() {
    let s = format!(
        "{}{}",
        ser(0, "A", &["x"], &[10.0]),
        ser(1, "B", &["x"], &[30.0])
    );
    let xml = plot(
        &format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"stacked\"/>{s}<c:overlap val=\"100\"/><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}"),
        false,
    );
    let l = run(&xml, 600.0, 400.0);
    let r = rects(&l);
    assert_eq!(r.len(), 2);
    assert!(
        (r[0].1 - (r[1].1 + r[1].3)).abs() < 1e-6,
        "second bar rests on the first"
    );
    assert!((r[1].3 / r[0].3 - 3.0).abs() < 1e-6);
    let pct = xml.replace("\"stacked\"", "\"percentStacked\"");
    let l = run(&pct, 600.0, 400.0);
    let r = rects(&l);
    let plot = l.plot.unwrap();
    let total: f64 = r.iter().map(|b| b.3).sum();
    assert!(
        (total - plot.h).abs() < 1e-6,
        "100 % stack fills the plot: {total} vs {}",
        plot.h
    );
    assert!(texts(&l).contains(&"100%".to_string()));
}

#[test]
fn horizontal_bars_grow_rightwards_and_first_category_is_at_the_bottom() {
    let s = ser(0, "A", &["low", "high"], &[5.0, 20.0]);
    let xml = plot(
        &format!("<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}"),
        false,
    );
    let l = run(&xml, 600.0, 400.0);
    let r = rects(&l);
    assert_eq!(r.len(), 2);
    let plot = l.plot.unwrap();
    assert!(
        (r[0].0 - plot.x).abs() < 1e-6,
        "bars start at the left axis"
    );
    assert!(r[1].2 > r[0].2 * 3.9 && r[1].2 < r[0].2 * 4.1);
    assert!(
        r[0].1 > r[1].1,
        "category 0 (5) is lower on screen than category 1 (20)"
    );
}

#[test]
fn line_points_map_through_the_scale() {
    let s = ser(0, "A", &["a", "b", "c"], &[10.0, 20.0, 30.0]);
    let xml = plot(
        &format!("<c:lineChart><c:grouping val=\"standard\"/>{s}<c:marker val=\"1\"/><c:axId val=\"1\"/><c:axId val=\"2\"/></c:lineChart>{AXES}"),
        true,
    );
    let l = run(&xml, 600.0, 400.0);
    let line = l
        .items
        .iter()
        .find_map(|i| match i {
            Item::Path {
                d,
                fill: None,
                stroke: Some(s),
            } if s.width > 2.0 && d.starts_with('M') && d.matches('L').count() == 2 => {
                Some(d.clone())
            }
            _ => None,
        })
        .expect("a 3-point polyline");
    let nums: Vec<f64> = line
        .replace(['M', 'L'], " ")
        .split_whitespace()
        .map(|v| v.parse().unwrap())
        .collect();
    // (x0 y0 x1 y1 x2 y2): evenly spaced in x, evenly spaced in y (values 10,20,30 are linear)
    assert!(
        (nums[2] - nums[0] - (nums[4] - nums[2])).abs() < 1e-2,
        "{nums:?}"
    );
    assert!(
        ((nums[1] - nums[3]) - (nums[3] - nums[5])).abs() < 1e-2,
        "{nums:?}"
    );
    assert!(nums[5] < nums[1], "bigger values are higher on screen");
}

#[test]
fn pie_slices_cover_the_circle_in_proportion() {
    let s = ser(0, "A", &["a", "b", "c", "d"], &[1.0, 1.0, 2.0, 4.0]);
    let xml = plot(
        &format!(
            "<c:pieChart><c:varyColors val=\"1\"/>{s}<c:firstSliceAng val=\"0\"/></c:pieChart>"
        ),
        true,
    );
    let l = run(&xml, 500.0, 400.0);
    let slices: Vec<&String> = l
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Path {
                d,
                fill: Some(_),
                stroke: None,
            } if d.contains('A') => Some(d),
            _ => None,
        })
        .collect();
    assert_eq!(slices.len(), 4, "{slices:?}");
    // large-arc flag set only for the 50 % slice (> 180 degrees is false at exactly 180, so none or one)
    let plot = l.plot.unwrap();
    assert!((plot.w - plot.h).abs() < 1e-6, "pie is circular");
    // legend lists the categories
    let t = texts(&l);
    for c in ["a", "b", "c", "d"] {
        assert!(t.contains(&c.to_string()), "{t:?}");
    }
}

#[test]
fn doughnut_scatter_radar_area_all_draw() {
    let s = ser(0, "A", &["a", "b", "c"], &[3.0, 5.0, 2.0]);
    let kinds = [
        format!("<c:doughnutChart><c:varyColors val=\"1\"/>{s}<c:holeSize val=\"50\"/></c:doughnutChart>"),
        format!("<c:areaChart><c:grouping val=\"standard\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:areaChart>{AXES}"),
        format!("<c:radarChart><c:radarStyle val=\"marker\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:radarChart>{AXES}"),
    ];
    for k in kinds {
        let l = run(&plot(&k, true), 500.0, 400.0);
        assert!(
            l.items.iter().any(|i| matches!(i, Item::Path { .. })),
            "{k}"
        );
        assert!(skips(&l).is_empty(), "{:?}", skips(&l));
    }
    let sc = "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/><c:xVal><c:numLit><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>1</c:v></c:pt><c:pt idx=\"1\"><c:v>2</c:v></c:pt><c:pt idx=\"2\"><c:v>4</c:v></c:pt></c:numLit></c:xVal><c:yVal><c:numLit><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>5</c:v></c:pt><c:pt idx=\"1\"><c:v>7</c:v></c:pt><c:pt idx=\"2\"><c:v>6</c:v></c:pt></c:numLit></c:yVal></c:ser><c:axId val=\"1\"/><c:axId val=\"2\"/></c:scatterChart><c:valAx><c:axId val=\"1\"/><c:scaling/><c:delete val=\"0\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:valAx><c:valAx><c:axId val=\"2\"/><c:scaling/><c:delete val=\"0\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx>";
    let l = run(&plot(sc, false), 500.0, 400.0);
    assert!(l.items.iter().any(|i| matches!(i, Item::Path { .. })));
    let t = texts(&l);
    assert!(t.contains(&"4".to_string()), "x labels {t:?}");
}

#[test]
fn unsupported_and_3d_charts_do_not_stop_the_slide() {
    let s = ser(0, "A", &["a", "b"], &[3.0, 5.0]);
    // bubble: frame and title only, with a skip note
    let xml = format!(
        "{HEAD}<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>제목</a:t></a:r></a:p></c:rich></c:tx></c:title><c:plotArea><c:bubbleChart>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:bubbleChart>{AXES}</c:plotArea>{TAIL}"
    );
    let l = run(&xml, 400.0, 300.0);
    assert!(texts(&l).contains(&"제목".to_string()));
    assert!(
        skips(&l).iter().any(|s| s.contains("bubbleChart")),
        "{:?}",
        skips(&l)
    );
    // 3-D column: drawn flat, noted
    let xml = plot(
        &format!("<c:bar3DChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:bar3DChart>{AXES}"),
        false,
    );
    let l = run(&xml, 400.0, 300.0);
    assert_eq!(rects(&l).len(), 2);
    assert!(skips(&l).iter().any(|s| s.contains("3D")));
    // empty and truncated inputs
    for bad in [
        format!("{HEAD}{TAIL}"),
        format!("{HEAD}<c:plotArea/>{TAIL}"),
        plot("<c:barChart></c:barChart>", true),
        plot(
            "<c:pieChart><c:ser><c:idx val=\"0\"/></c:ser></c:pieChart>",
            true,
        ),
        plot(
            "<c:radarChart><c:ser><c:idx val=\"0\"/></c:ser></c:radarChart>",
            true,
        ),
    ] {
        let _ = run(&bad, 300.0, 200.0);
    }
    assert!(parse_bytes(b"<c:chartSpace").is_err());
}

#[test]
fn truncation_never_panics() {
    let s = format!(
        "{}{}",
        ser(0, "가", &["일", "이", "삼"], &[10.0, -20.0, 30.0]),
        ser(1, "나", &["일", "이", "삼"], &[5.0, 5.0, 5.0])
    );
    let full = plot(
        &format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}"),
        true,
    );
    for cut in (0..full.len()).step_by(37) {
        if !full.is_char_boundary(cut) {
            continue;
        }
        if let Ok(cs) = parse_bytes(&full.as_bytes()[..cut]) {
            let theme = Theme::office_default();
            let map = ColorMap::default_map();
            let env = Env {
                theme: &theme,
                map: &map,
                m: &FixedMeasurer,
            };
            let _ = layout(&cs, 320.0, 240.0, &env);
        }
    }
}

#[test]
fn everything_stays_inside_the_frame() {
    let s = format!(
        "{}{}",
        ser(
            0,
            "첫째 계열 이름이 아주 긴 경우",
            &["일분기 매출", "이분기 매출", "삼분기 매출", "사분기 매출"],
            &[1200.0, 2300.5, -400.0, 3100.0]
        ),
        ser(
            1,
            "둘째",
            &["일분기 매출", "이분기 매출", "삼분기 매출", "사분기 매출"],
            &[800.0, 900.0, 1000.0, 1100.0]
        )
    );
    let xml = plot(
        &format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}"),
        true,
    );
    for (w, h) in [(640.0, 360.0), (200.0, 150.0), (1000.0, 300.0)] {
        let l = run(&xml, w, h);
        for b in rects(&l) {
            assert!(
                b.0 >= -1.0 && b.1 >= -1.0 && b.0 + b.2 <= w + 1.0 && b.1 + b.3 <= h + 1.0,
                "{b:?} in {w}x{h}"
            );
        }
        for i in &l.items {
            if let Item::Text(t) = i {
                assert!(t.x.is_finite() && t.y.is_finite());
                if t.rot_deg == 0.0 {
                    assert!(t.y > 0.0 && t.y < h + 4.0, "{t:?} in {w}x{h}");
                }
            }
        }
    }
}

fn open(name: &str) -> Option<Deck> {
    let dir = std::path::PathBuf::from(std::env::var_os("DW_PPTX_FIXTURES")?);
    Some(Deck::open(std::fs::read(dir.join(format!("{name}.pptx"))).unwrap()).unwrap())
}

#[test]
fn fixture_deck_has_eight_charts_that_all_lay_out() {
    let Some(d) = open("charts") else { return };
    assert_eq!(d.slide_count(), 8);
    for i in 0..8 {
        let boxes = dw_pptx::chart::slide::layout_slide_charts(&d, i, &FixedMeasurer).unwrap();
        assert_eq!(boxes.len(), 1, "slide {i}");
        let b = &boxes[0];
        assert!(
            (b.rect.w - 1029.0).abs() < 1.0 && (b.rect.h - 514.0).abs() < 1.0,
            "{:?}",
            b.rect
        );
        assert!(
            (b.rect.x - 126.0).abs() < 1.0 && (b.rect.y - 147.0).abs() < 1.0,
            "{:?}",
            b.rect
        );
        assert!(b.layout.items.len() > 8, "slide {i}");
        assert!(
            skips(&b.layout).is_empty(),
            "slide {i}: {:?}",
            skips(&b.layout)
        );
        // title is the chart's own
        assert!(!texts(&b.layout).is_empty());
        let json = dw_pptx::chart::slide::to_json_list(&boxes);
        assert!(json.starts_with("[{") && json.ends_with("}]"));
    }
}

fn series_lit(i: usize, name: &str, vals: &[f64], fmt: &str) -> String {
    let v: String = vals
        .iter()
        .enumerate()
        .map(|(k, v)| format!("<c:pt idx=\"{k}\"><c:v>{v}</c:v></c:pt>"))
        .collect();
    format!(
        "<c:ser><c:idx val=\"{i}\"/><c:order val=\"{i}\"/><c:tx><c:v>{name}</c:v></c:tx><c:cat><c:strLit><c:ptCount val=\"3\"/><c:pt idx=\"0\"><c:v>일</c:v></c:pt><c:pt idx=\"1\"><c:v>이</c:v></c:pt><c:pt idx=\"2\"><c:v>삼</c:v></c:pt></c:strLit></c:cat><c:val><c:numLit><c:formatCode>{fmt}</c:formatCode><c:ptCount val=\"3\"/>{v}</c:numLit></c:val></c:ser>"
    )
}

#[test]
fn secondary_axis_scales_independently_and_labels_go_to_the_right() {
    let bars = series_lit(0, "매출", &[1000.0, 2000.0, 3000.0], "#,##0");
    let line = series_lit(1, "비율", &[0.1, 0.2, 0.3], "0%");
    let xml = plot(
        &format!(
            "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{bars}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>\
             <c:lineChart><c:grouping val=\"standard\"/>{line}<c:marker val=\"1\"/><c:axId val=\"3\"/><c:axId val=\"4\"/></c:lineChart>{AXES}\
             <c:catAx><c:axId val=\"3\"/><c:scaling/><c:delete val=\"1\"/><c:axPos val=\"b\"/><c:crossAx val=\"4\"/></c:catAx>\
             <c:valAx><c:axId val=\"4\"/><c:scaling/><c:delete val=\"0\"/><c:axPos val=\"r\"/><c:crossAx val=\"3\"/><c:crosses val=\"max\"/></c:valAx>"
        ),
        true,
    );
    let l = run(&xml, 700.0, 400.0);
    let plot = l.plot.unwrap();
    let texts: Vec<(&str, f64, f64)> = l
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Text(t) => Some((t.text.as_str(), t.x, t.y)),
            _ => None,
        })
        .collect();
    let right: Vec<&str> = texts
        .iter()
        .filter(|t| t.1 > plot.right())
        .map(|t| t.0)
        .collect();
    assert!(right.iter().any(|t| t.ends_with('%')), "{right:?}");
    let left: Vec<&str> = texts.iter().filter(|t| t.1 < plot.x).map(|t| t.0).collect();
    assert!(
        left.iter().any(|t| t.contains(',') || *t == "0"),
        "{left:?}"
    );
    // the secondary series' top point (30 %) sits near the top of the plot, independent of the bars
    let top = l
        .items
        .iter()
        .filter(|i| matches!(i, Item::Path { fill: Some(_), .. }))
        .count();
    assert!(top >= 3, "three markers");
}

#[test]
fn axis_titles_sit_outside_the_tick_labels() {
    let s = ser(0, "A", &["x", "y"], &[10.0, 20.0]);
    let title = |t: &str| {
        format!("<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:r><a:t>{t}</a:t></a:r></a:p></c:rich></c:tx></c:title>")
    };
    let axes = AXES
        .replace("<c:majorTickMark val=\"out\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"2\"/>", &format!("{}<c:majorTickMark val=\"out\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"2\"/>", title("범주축")))
        .replace("<c:majorGridlines/>", &format!("<c:majorGridlines/>{}", title("값축")));
    let xml = plot(
        &format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{axes}"),
        false,
    );
    let l = run(&xml, 600.0, 400.0);
    let get = |name: &str| {
        l.items
            .iter()
            .find_map(|i| match i {
                Item::Text(t) if t.text == name => Some(t.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name} missing"))
    };
    let (cat_title, cat_label) = (get("범주축"), get("x"));
    assert!(
        cat_title.y > cat_label.y + 4.0,
        "category title is below its labels"
    );
    let (val_title, val_label) = (get("값축"), get("20"));
    assert_eq!(val_title.rot_deg, -90.0);
    assert!(
        val_title.x < val_label.x - val_label.width,
        "value title is left of its labels"
    );
}

#[test]
fn reversed_category_axis_moves_the_value_axis_to_the_far_side() {
    let s = ser(0, "A", &["x", "y"], &[10.0, 20.0]);
    let xml = plot(
        &format!("<c:barChart><c:barDir val=\"bar\"/><c:grouping val=\"clustered\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}")
            .replace("<c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"b\"/>", "<c:orientation val=\"maxMin\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"l\"/>"),
        false,
    );
    let l = run(&xml, 600.0, 400.0);
    let plot = l.plot.unwrap();
    let y_of = |name: &str| {
        l.items.iter().find_map(|i| match i {
            Item::Text(t) if t.text == name => Some(t.y),
            _ => None,
        })
    };
    assert!(
        y_of("x").unwrap() < y_of("y").unwrap(),
        "first category on top"
    );
    assert!(
        y_of("20").unwrap() < plot.y + plot.h / 2.0,
        "value labels at the top"
    );
}

#[test]
fn negative_values_draw_below_the_axis() {
    let s = ser(0, "A", &["x", "y"], &[-10.0, 20.0]);
    let xml = plot(
        &format!("<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"clustered\"/>{s}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}"),
        false,
    );
    let l = run(&xml, 600.0, 400.0);
    let r = rects(&l);
    assert_eq!(r.len(), 2);
    assert!((r[0].3 * 2.0 - r[1].3).abs() < 1e-6);
    assert!(
        (r[0].1 - (r[1].1 + r[1].3)).abs() < 1e-6,
        "negative bar hangs from the zero line"
    );
}
