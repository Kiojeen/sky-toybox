//! Preferences, the shortcut list, About, and the question about unsaved work.

use super::Window;
use crate::app::App;
use crate::core::prefs::Keys;
use crate::core::{APP_NAME, Action, Pick, Section, pick};
use crate::stage::detail::Detail;
use egui::{Align, Button, Key, Layout, Modal, vec2};
use ui::icon::{Icon, icon_button};
use ui::theme::{Group, Type, UiThemeId, radius, space};
use ui::widgets::{ValueFormat, dialog_frame, hint, key_hint, property_with, section_label, segmented, slider_row, tab_strip, toggle_row};
use ui::{Form, apply_scaled, palette};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tab {
    #[default]
    General,
    Look,
    Keys,
    Agents,
}

#[derive(Default)]
pub struct PrefsUi {
    tab: Tab,
    /// The action waiting for its new key.
    asking: Option<&'static str>,
    refused: Option<String>,
    folder: Option<Pick>,
    /// The section whose shortcuts are listed, once the user picked one.
    keys_of: Option<Section>,
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    if app.shell.unsaved.is_some() {
        unsaved(app, ctx);
        return;
    }
    let Some(which) = app.shell.show else { return };
    let (title, size) = match which {
        Window::Preferences => ("Preferences", vec2(560.0, 620.0)),
        Window::Shortcuts => ("Shortcuts", vec2(620.0, 480.0)),
        Window::Tutorials => ("Tutorials", vec2(560.0, 620.0)),
        Window::About => ("About", vec2(460.0, 420.0)),
        Window::Fetch => ("Bring Sky here", vec2(460.0, 620.0)),
    };
    let screen = ctx.content_rect().size();
    let size = size.min(screen - if Form::now(ctx).is_small() { vec2(40.0, 40.0) } else { vec2(80.0, 80.0) });
    let mut close = false;
    let m = Modal::new(egui::Id::unique(title)).frame(dialog_frame()).show(ctx, |ui| {
        ui.set_min_size(size);
        ui.set_max_size(size);
        ui.horizontal(|ui| {
            ui.label(Type::Title.text(title));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = icon_button(ui, Icon::Close, "Close  Esc").clicked());
        });
        ui.add_space(space::S);
        match which {
            Window::Preferences => preferences(app, ui),
            Window::Shortcuts => shortcuts(app, ui),
            Window::Tutorials => tutorials(app, ui),
            Window::About => {
                egui::ScrollArea::vertical().id_salt("about").show(ui, about);
            }
            Window::Fetch => super::fetch::show(app, ui),
        }
    });
    if close || (m.should_close() && app.shell.prefs_ui.asking.is_none()) {
        app.shell.show = None;
        app.shell.prefs_ui.refused = None;
        app.shell.prefs_ui.keys_of = None;
    }
}

fn unsaved(app: &mut App, ctx: &egui::Context) {
    let (mut save, mut drop, mut stay) = (false, false, false);
    let m = ui::form::dialog(ctx, "unsaved", 380.0, |ui| {
        ui.label(Type::Title.text(format!("Save \u{201c}{}\u{201d}?", app.session.title())));
        ui.add_space(space::XS);
        ui.label("It has changes that are not saved. They are lost if you do not save them.");
        ui.add_space(space::L);
        ui.horizontal(|ui| {
            drop = ui.button("Do not save").clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = ui.add(Button::new(egui::RichText::new("Save").color(palette().on_accent())).fill(palette().accent));
                save = b.clicked();
                stay = ui.button("Cancel").clicked();
            });
        });
        // A button that has the focus takes the key itself.
        save |= ui.input(|i| i.key_pressed(Key::Enter)) && ui.memory(|m| m.focused().is_none());
    });
    if !(save || drop || stay || m.should_close()) {
        return;
    }
    let then = app.shell.unsaved.take();
    if save {
        app.save(ctx, false, then);
    } else if drop && let Some(then) = then {
        app.proceed(ctx, then);
    }
}

/// The music of the open level.
fn level_music(app: &mut App, ui: &mut egui::Ui) {
    section_label(ui, "Level music");
    toggle_row(ui, "Play the level's own music", &mut app.prefs.level_music.on);
    ui.add_enabled_ui(app.prefs.level_music.on, |ui| {
        slider_row(ui, "Volume", &mut app.prefs.level_music.volume, 0.0..=1.0, 0.6, ValueFormat::PERCENT);
    });
    hint(ui, "A level plays the music the game gives it while it is open, and fades it out when you leave. It waits while a sheet or a sound plays.");
}

fn preferences(app: &mut App, ui: &mut egui::Ui) {
    let s = &mut app.shell.prefs_ui;
    let tab = tab_strip(ui, s.tab, &[(Tab::General, "General"), (Tab::Look, "Look"), (Tab::Keys, "Keys"), (Tab::Agents, "Agents")][..if phone::HERE { 3 } else { 4 }]);
    if tab != s.tab {
        (s.tab, s.asking, s.refused) = (tab, None, None);
    }
    ui.add_space(space::S);
    egui::ScrollArea::vertical().id_salt("prefs").auto_shrink(false).show(ui, |ui| match tab {
        Tab::General => {
            section_label(ui, "Sky");
            let at = app.lib.root.as_ref().map_or("Not found".into(), |r| r.display().to_string());
            property_with(ui, "Folder", |ui| ui.add(egui::Label::new(&at).truncate()).on_hover_text(&at));
            ui.horizontal(|ui| {
                if ui.button("Choose\u{2026}").clicked() {
                    app.actions.push(Action::ChooseGameFolder);
                }
                if !phone::HERE && app.prefs.game_path.is_some() && ui.button("Find it again").on_hover_text("Forget this folder and look in Steam's libraries").clicked() {
                    app.prefs.game_path = None;
                    match data::game::install::find_install(None) {
                        Some(root) => {
                            app.lib = crate::core::Library::open(&root, ui.ctx());
                            app.stage.reset();
                        }
                        None => app.notes.error("Sky was not found in Steam's libraries"),
                    }
                }
            });
            hint(ui, "Sky Toybox only reads this folder. It never changes the game.");
            section_label(ui, "Exports");
            let to = app.prefs.exports().display().to_string();
            property_with(ui, "Folder", |ui| ui.add(egui::Label::new(&to).truncate()).on_hover_text(&to));
            // A phone's shared folders each take one kind of file, so there is no choosing.
            ui.add_enabled_ui(!phone::HERE, |ui| ui.horizontal(|ui| {
                if ui.button("Choose\u{2026}").clicked() {
                    app.shell.prefs_ui.folder = Some(Pick::folder(ui.ctx(), &app.prefs.exports(), "Choose where exports go"));
                }
                if app.prefs.export_dir.is_some() && ui.button("Use the Pictures folder").clicked() {
                    app.prefs.export_dir = None;
                }
            }));
            if let Some(p) = pick::chosen(&mut app.shell.prefs_ui.folder) {
                app.prefs.export_dir = Some(p);
            }
            if phone::HERE {
                section_label(ui, "Touch");
                toggle_row(ui, "Vibrate", &mut app.prefs.haptics);
                hint(ui, "A short tap for buttons, sliders and the keys of the pad. The phone's own setting for touch vibration has the last word.");
            }
            section_label(ui, "Walking and flying");
            toggle_row(ui, "Endless flaps", &mut app.prefs.endless_flaps);
            hint(ui, "The cape's light never runs out, so the kid can flap and dive for as long as it likes.");
            toggle_row(ui, "Movement sounds", &mut app.prefs.movement_sounds);
            hint(ui, "The game's own sounds while walking and flying. The speaker on the walk's bar switches them too.");
            let m = &mut app.prefs.move_sounds;
            toggle_row(ui, "Footsteps", &mut m.footsteps);
            hint(ui, "Steps, landings and jumps, and the steps of walkers in an exported film.");
            toggle_row(ui, "Flight", &mut m.flight);
            hint(ui, "Flaps, the take-off, wind, boosts and dives.");
            toggle_row(ui, "Slides", &mut m.slides);
            slider_row(ui, "Volume", &mut m.volume, 0.0..=1.0, 1.0, ValueFormat::PERCENT);
            level_music(app, ui);
        }
        Tab::Look => {
            let before = (app.prefs.theme, app.prefs.accent, app.prefs.font_size, app.prefs.ui_scale);
            for group in Group::ALL {
                section_label(ui, group.label());
                let themes: Vec<_> = group.themes().collect();
                for row in themes.chunks(3) {
                    ui.horizontal(|ui| {
                        for &t in row {
                            swatch(ui, t, &mut app.prefs.theme);
                        }
                    });
                }
            }
            section_label(ui, "Accent");
            accents(ui, &mut app.prefs.accent);
            section_label(ui, "Size");
            slider_row(ui, "Text", &mut app.prefs.font_size, 11.0..=18.0, 13.0, ValueFormat::unit(0, " pt"));
            property_with(ui, "Everything", |ui| {
                let options = if phone::HERE { [0.9, 1.0, 1.1, 1.2, 1.35, 1.5] } else { [0.8, 0.9, 1.0, 1.25, 1.5, 2.0] };
                let options = options.map(|k| (k, format!("{:.0}%", k * 100.0)));
                segmented(ui, &mut app.prefs.ui_scale, &options.each_ref().map(|(k, t)| (*k, t.as_str())));
            });
            section_label(ui, "3D picture");
            property_with(ui, "Detail", |ui| {
                segmented(ui, &mut app.prefs.detail, &[(Detail::Auto, "Automatic"), (Detail::Full, "Full"), (Detail::Medium, "Medium"), (Detail::Low, "Low")]);
            });
            hint(ui, "Less detail draws large levels faster. Automatic lowers it only while frames come slowly. Pictures and films you export always have full detail.");
            if before != (app.prefs.theme, app.prefs.accent, app.prefs.font_size, app.prefs.ui_scale) {
                ui::theme::set_accent(app.prefs.accent);
                apply_scaled(ui.ctx(), app.prefs.font_size, app.prefs.ui_scale, app.prefs.theme);
            }
        }
        Tab::Keys => {
            keys(&mut app.shell.prefs_ui, &mut app.prefs.keys, ui);
        }
        Tab::Agents => agents(app, ui),
    });
}

/// How an AI agent is told about this program, so that it can work with it.
fn agents(app: &mut App, ui: &mut egui::Ui) {
    let (program, args) = command();
    let line: Vec<String> = std::iter::once(&program).chain(&args).map(|w| quoted(w)).collect();
    section_label(ui, "Work by an agent");
    ui.label("An AI agent that speaks MCP, such as Claude Code, can work here for you: it makes films, writes music and picks outfits. For a film it chooses levels, dresses and directs kids, moves the camera, adds music, looks at the result and saves the video.");
    hint(ui, "It works beside this window, on films of its own, and reads your install like the app does. What it sees of your game goes to the agent's maker.");
    for (title, about, text) in [
        ("Claude Code", "Run this once in a terminal, then ask for a film.", format!("claude mcp add --scope user sky-toybox -- {}", line.join(" "))),
        ("Other agents", "Add this to the agent's list of MCP servers.", serde_json::json!({"mcpServers": {"sky-toybox": {"command": program, "args": args}}}).to_string()),
    ] {
        section_label(ui, title);
        ui.label(about);
        ui.add(egui::Label::new(egui::RichText::new(&text).monospace()).wrap());
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(text);
            app.notes.info("Copied");
        }
    }
    section_label(ui, "Then");
    ui.label("Say what the film is about, how long it should be and how it should feel. Saved films open here like any project, so you can go on by hand.");
}

/// The program and its words that start the server for agents, from outside the app.
fn command() -> (String, Vec<String>) {
    if let Some(id) = data::paths::flatpak_id() {
        return ("flatpak".into(), ["run", &id, "mcp"].map(str::to_owned).into());
    }
    // An AppImage runs from a folder that is gone when it closes, and tells where its file is.
    let exe = std::env::var_os("APPIMAGE").map(std::path::PathBuf::from).or_else(|| std::env::current_exe().ok());
    (exe.map_or_else(|| "sky-toybox".into(), |p| p.display().to_string()), vec!["mcp".into()])
}

/// A path as one word of a command line.
fn quoted(path: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+".contains(c);
    match () {
        () if path.chars().all(plain) => path.to_owned(),
        () if cfg!(windows) => format!("\"{path}\""),
        () => format!("'{}'", path.replace('\'', r"'\''")),
    }
}

/// A theme's own colours as a small picture of the app. Three to a row.
fn swatch(ui: &mut egui::Ui, t: UiThemeId, current: &mut UiThemeId) {
    let c = ui::Palette::for_id(t);
    let w = ((ui.max_rect().width() - 2.0 * space::S) / 3.0).floor();
    let (r, resp) = ui.allocate_exact_size(vec2(w, 34.0), egui::Sense::click());
    let on = *current == t;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, t.label()));
    let paint = ui.painter();
    paint.rect_filled(r, radius(), c.region);
    let side = egui::Rect::from_min_size(r.min, vec2(30.0, r.height()));
    paint.rect_filled(side, egui::CornerRadius { nw: radius(), sw: radius(), ne: 0, se: 0 }, c.header);
    paint.circle_filled(side.center(), 5.0, c.accent);
    ui::widgets::paint_text(paint, r.left_center() + vec2(42.0, 0.0), t.label(), Type::Body.font(), c.text, w - 50.0);
    let edge = if on { palette().accent } else if resp.hovered() { palette().focus } else { palette().hairline };
    paint.rect_stroke(r, radius(), egui::Stroke::new(if on { 2.0 } else { 1.0 }, edge), egui::StrokeKind::Inside);
    if resp.clicked() {
        *current = t;
    }
}

/// The theme's accent, a few others, and any colour at all.
fn accents(ui: &mut egui::Ui, accent: &mut Option<[u8; 3]>) {
    const PICKS: [(&str, [u8; 3]); 10] = [
        ("Blue", [92, 148, 208]),
        ("Cyan", [61, 190, 214]),
        ("Teal", [64, 190, 160]),
        ("Green", [112, 184, 92]),
        ("Gold", [222, 178, 72]),
        ("Orange", [232, 132, 72]),
        ("Red", [224, 84, 92]),
        ("Rose", [240, 110, 150]),
        ("Pink", [244, 122, 204]),
        ("Violet", [164, 128, 244]),
    ];
    ui.horizontal(|ui| {
        if ui.add(Button::selectable(accent.is_none(), "The theme's").min_size(vec2(0.0, ui::theme::control()))).clicked() {
            *accent = None;
        }
        ui.spacing_mut().item_spacing.x = space::XS;
        for (name, rgb) in PICKS {
            let (r, resp) = ui.allocate_exact_size(vec2(ui::theme::control(), ui::theme::control()), egui::Sense::click());
            let on = *accent == Some(rgb);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
            let [x, y, z] = rgb;
            ui.painter().circle_filled(r.center(), 8.0, egui::Color32::from_rgb(x, y, z));
            if on || resp.hovered() || resp.has_focus() {
                ui.painter().circle_stroke(r.center(), 10.5, egui::Stroke::new(if on { 2.0 } else { 1.0 }, palette().text));
            }
            if resp.on_hover_text(name).clicked() {
                *accent = Some(rgb);
            }
        }
        let shown = palette().accent;
        let mut own = accent.unwrap_or([shown.r(), shown.g(), shown.b()]);
        if ui.color_edit_button_srgb(&mut own).on_hover_text("Any colour").changed() {
            *accent = Some(own);
        }
    });
}

fn keys(s: &mut PrefsUi, keys: &mut Keys, ui: &mut egui::Ui) {
    if let Some(id) = s.asking {
        let pressed = ui.input(|i| i.events.iter().find_map(|e| match e {
            egui::Event::Key { key, pressed: true, .. } => Some(*key),
            _ => None,
        }));
        if let Some(k) = pressed {
            s.asking = None;
            if k != Key::Escape {
                s.refused = keys.conflict(id, k.name()).map(|why| format!("{}: {why}", k.name()));
                if s.refused.is_none() {
                    keys.set(id, k.name().to_owned());
                }
            }
        }
    }
    let rows: Vec<_> = keys.rows().into_iter().map(|(a, b, c)| (a, b, c.to_owned())).collect();
    for (id, label, key) in rows {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), ui::theme::row()), Layout::left_to_right(Align::Center), |ui| {
            ui.label(label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let asking = s.asking == Some(id);
                let text = if asking { "Press a key" } else { &key };
                if ui.add(Button::new(text).selected(asking).min_size(vec2(96.0, ui::theme::control()))).clicked() {
                    s.asking = (!asking).then_some(id);
                    s.refused = None;
                }
            });
        });
    }
    if let Some(r) = &s.refused {
        ui.colored_label(palette().warn(), r);
    }
    ui.add_space(space::S);
    if *keys != Keys::default() && ui.button("Put back the first keys").clicked() {
        *keys = Keys::default();
    }
}

/// The app's keys on the left, those of one section on the right; one below the other where it is
/// narrow.
fn shortcuts(app: &mut App, ui: &mut egui::Ui) {
    let everywhere = [
        ("Ctrl+K", "Search everything"),
        ("Ctrl+1 to 9", "Go to a section"),
        ("Ctrl+Page up, Page down", "The section before, the next"),
        ("Ctrl+E", "Export what the section makes"),
        ("Ctrl+N", "New project"),
        ("Ctrl+O", "Open"),
        ("Ctrl+S", "Save"),
        ("Ctrl+Shift+S", "Save as"),
        ("Ctrl+Z", "Undo"),
        ("Ctrl+Shift+Z", "Redo"),
        ("Ctrl+,", "Preferences"),
        ("Ctrl+Q", "Quit"),
        ("F1", "This list"),
        ("Tab", "Move the focus"),
        ("Esc", "Close or cancel"),
    ];
    let line = |ui: &mut egui::Ui, keys: &str, what: &str| {
        ui.allocate_ui_with_layout(vec2(ui.available_width(), ui::theme::control()), Layout::right_to_left(Align::Center), |ui| {
            key_hint(ui, keys);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(what).truncate()));
        });
    };
    // The film and the world share the stage's keys with Avatar.
    let tabs = [Section::Avatar, Section::Live, Section::Animate, Section::Film, Section::Textures, Section::Audio, Section::Music, Section::Print];
    let now = match app.section {
        Section::Home | Section::World => Section::Avatar,
        s => s,
    };
    let mut shown = app.shell.prefs_ui.keys_of.unwrap_or(now);
    egui::ScrollArea::vertical().id_salt("keys").auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = space::XL;
        ui.columns(if ui.available_width() < 480.0 { 1 } else { 2 }, |c| {
            section_label(&mut c[0], "Everywhere");
            for (keys, what) in everywhere {
                line(&mut c[0], keys, what);
            }
            line(&mut c[0], &app.prefs.keys.hide_ui, "Hide the interface");
            let last = c.len() - 1;
            let ui = &mut c[last];
            ui.add_space(space::S);
            ui.spacing_mut().item_spacing.x = space::S;
            egui::ComboBox::from_id_salt("keys-of").width(ui.available_width()).selected_text(named(shown)).show_ui(ui, |ui| {
                for s in tabs {
                    ui.selectable_value(&mut shown, s, named(s));
                }
            });
            ui.add_space(2.0);
            for (keys, what) in app.sections.get(shown).shortcuts(&app.prefs.keys) {
                line(ui, &keys, what);
            }
        });
    });
    if shown != now || app.shell.prefs_ui.keys_of.is_some() {
        app.shell.prefs_ui.keys_of = Some(shown);
    }
}

fn named(s: Section) -> &'static str {
    if s == Section::Avatar { "Avatar and World" } else { s.title() }
}

fn tutorials(app: &mut App, ui: &mut egui::Ui) {
    let room = ui.available_height() - ui::theme::control() - 2.0 * space::M;
    ui.allocate_ui(vec2(ui.available_width(), room), |ui| super::guide::list(app, ui));
    ui.add_space(space::M);
    ui.horizontal(|ui| {
        crate::sections::film::example::menu(ui, &mut |a| app.actions.push(a));
        if !Form::now(ui.ctx()).is_small() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(Type::Caption.weak("The ? at the top explains the open section")));
        }
    });
}

fn about(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let mark = ui::brand::ui_texture(ui.ctx(), crate::core::EMBLEM);
        ui.add(egui::Image::new((mark.id(), egui::vec2(40.0, 40.0))));
        ui.label(Type::Title.text(format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION"))));
    });
    ui.label("A toybox for Sky: Children of the Light. Dress kids, explore and furnish the levels, make short films, look into the textures and sounds, and print figures.");
    ui.add_space(space::S);
    ui.label("It holds nothing from the game. Everything you see is read from your own copy of Sky while the app runs.");
    ui.add_space(space::S);
    ui.label("Unofficial and made by fans. Not affiliated with or endorsed by thatgamecompany. Sky: Children of the Light and its content belong to thatgamecompany.");
    ui.add_space(space::M);
    super::author::card(ui);
    ui.add_space(space::M);
    ui.label(Type::Body.weak("PolyForm Noncommercial License 1.0.0. With egui, wgpu, OpenH264 by Cisco, IBM Plex Sans and JetBrains Mono, under their own licences; THIRD-PARTY.md lists them."));
}
