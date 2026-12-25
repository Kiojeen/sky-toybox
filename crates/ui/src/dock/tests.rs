use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum P {
    A,
    B,
    C,
    D,
}

impl Panel for P {
    const ALL: &'static [P] = &[P::A, P::B, P::C, P::D];
    fn title(self) -> &'static str {
        ["Alpha", "Beta", "Gamma", "Delta"][self as usize]
    }
    fn purpose(self) -> &'static str {
        "test"
    }
}

fn layout() -> DockLayout<P> {
    DockLayout {
        left: Side::new(300.0, [Stack::new([P::A, P::B])]),
        right: Side::new(320.0, [Stack::new([P::C])]),
        bottom: Side::new(200.0, [Stack::new([P::D])]),
        floats: vec![],
    }
}

fn frame(ctx: &egui::Context, dock: &mut Dock<P>, seen: &mut Vec<(P, Rect)>, size: Vec2) {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| {
        let area = ui.max_rect();
        let mut body = |ui: &mut egui::Ui, p: P| {
            seen.push((p, ui.max_rect()));
            // Content that asks for far more room than the panel has.
            ui.label("a very long line that does not fit into any sensible panel ".repeat(6));
            ui.add_sized([900.0, 20.0], egui::Button::new("wide"));
        };
        dock.show(ui, area, &mut body);
        dock.show_floats(ui, area, &mut body);
    });
    out.textures_delta.clear();
}

/// A panel has its remembered size on the first frame it is open and keeps it.
#[test]
fn panels_open_at_their_size_and_never_settle() {
    let ctx = egui::Context::default();
    super::super::theme::install_fonts(&ctx);
    let mut dock = Dock::new(layout());
    dock.side_mut(Edge::Left).collapsed = true;
    for _ in 0..3 {
        frame(&ctx, &mut dock, &mut Vec::new(), vec2(1280.0, 720.0));
    }
    dock.reveal(P::B, Edge::Left);
    let mut first = None;
    for n in 0..10 {
        let mut seen = Vec::new();
        frame(&ctx, &mut dock, &mut seen, vec2(1280.0, 720.0));
        let rect = seen.iter().find(|(p, _)| *p == P::B).expect("panel shown").1;
        assert_eq!(*first.get_or_insert(rect), rect, "frame {n}");
    }
    assert_eq!(first.unwrap().width(), 299.0, "remembered width less its hairline");
}

#[test]
fn the_centre_keeps_room_in_a_small_window() {
    let dock = Dock::new(layout());
    for w in [700.0, 1000.0, 1600.0, 2560.0] {
        let (l, r, b, c) = dock.arrange(Rect::from_min_size(Pos2::ZERO, vec2(w, 640.0)));
        assert!(c.width() >= CENTRE_MIN.x - 1.0, "{w}: {c:?}");
        assert!(c.height() >= CENTRE_MIN.y);
        assert_eq!(l.right(), c.left());
        assert_eq!(r.left(), c.right());
        assert_eq!(b.top(), c.bottom());
    }
}

#[test]
fn panels_move_between_stacks_and_survive_saving() {
    let mut dock = Dock::new(layout());
    dock.place(P::C, Drop::Join(Edge::Left, 0));
    assert!(dock.layout.right.empty());
    assert!(dock.is_showing(P::C));
    dock.place(P::C, Drop::Split(Edge::Left, 1));
    assert_eq!(dock.layout.left.stacks.len(), 2);
    dock.place(P::D, Drop::Float(pos2(40.0, 40.0)));
    assert!(dock.is_showing(P::D) && dock.layout.bottom.empty());
    dock.close(P::A);
    assert!(!dock.contains(P::A));
    dock.reveal(P::A, Edge::Right);
    assert!(dock.is_showing(P::A));
    let json = serde_json::to_string(&dock.layout).unwrap();
    let back: DockLayout<P> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, dock.layout);
    // Every panel is somewhere exactly once.
    let dup = Dock::new(DockLayout { right: Side::new(300.0, [Stack::new([P::A, P::A])]), ..layout() });
    assert!(dup.layout.right.empty());
}

/// However small the window, an open panel is wide enough to read and to lay out, and what
/// folds for want of room comes back with it.
#[test]
fn sides_fold_in_a_small_window_and_come_back() {
    let ctx = egui::Context::default();
    super::super::theme::install_fonts(&ctx);
    let mut dock = Dock::new(layout());
    let shown = |dock: &mut Dock<P>, w: f32, h: f32| {
        let mut seen = Vec::new();
        frame(&ctx, dock, &mut seen, vec2(w, h));
        for (p, r) in &seen {
            assert!(r.width() >= BODY_MIN.x && r.height() >= BODY_MIN.y, "{p:?} at {w}x{h}: {r:?}");
        }
        seen.iter().map(|(p, _)| *p).collect::<Vec<_>>()
    };
    assert_eq!(shown(&mut dock, 1280.0, 720.0), [P::A, P::C, P::D]);
    assert_eq!(shown(&mut dock, 700.0, 720.0), [P::A, P::D], "room for one side");
    assert!(!dock.is_showing(P::C));
    dock.reveal(P::C, Edge::Right);
    assert_eq!(shown(&mut dock, 700.0, 720.0), [P::C, P::D], "what is asked for opens");
    assert_eq!(shown(&mut dock, 1280.0, 720.0), [P::A, P::C, P::D]);
    assert!(!dock.layout.left.collapsed, "folding is not saved");
    for (w, h) in [(0.0, 0.0), (20.0, 10.0), (100.0, 900.0), (250.0, 60.0)] {
        shown(&mut dock, w, h);
    }
}

#[test]
fn a_phone_shows_one_panel_at_a_time() {
    let ctx = egui::Context::default();
    super::super::theme::install_fonts(&ctx);
    let mut dock = Dock::new(layout());
    let shown = |dock: &mut Dock<P>, w: f32, h: f32| {
        let mut seen = Vec::new();
        // A sheet takes a few frames to come up or go away.
        for _ in 0..20 {
            seen.clear();
            frame(&ctx, dock, &mut seen, vec2(w, h));
        }
        for (p, r) in &seen {
            assert!(r.width() >= BODY_MIN.x && r.height() >= BODY_MIN.y, "{p:?} at {w}x{h}: {r:?}");
        }
        seen.iter().map(|(p, _)| *p).collect::<Vec<_>>()
    };
    assert_eq!(shown(&mut dock, 343.0, 640.0), [P::A]);
    assert_eq!(shown(&mut dock, 690.0, 300.0), [P::A], "held sideways");
    dock.reveal(P::C, Edge::Right);
    assert_eq!(shown(&mut dock, 343.0, 640.0), [P::C], "what is asked for opens");
    assert!(dock.is_showing(P::C) && !dock.is_showing(P::A));
    dock.small.closed = true;
    assert_eq!(shown(&mut dock, 343.0, 640.0), []);
    dock.reveal(P::D, Edge::Bottom);
    assert_eq!(shown(&mut dock, 343.0, 640.0), [P::D]);
    assert_eq!(shown(&mut dock, 1280.0, 720.0), [P::A, P::C, P::D], "a large window is as it was");
}
