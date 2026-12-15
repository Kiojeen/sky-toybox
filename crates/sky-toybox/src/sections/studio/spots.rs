//! The camera: lens, ready-made angles, the user's saved views and the game's own.

use crate::stage::tour::look_through;
use crate::core::{Action, Cx, Scene};
use crate::stage::{Stage, camera_of, saved_camera};
use crate::stage::view::preset_label;
use sky_data::scene::CameraShotDef;
use sky_data::world::camera_spots::{CameraSpot, SpotKind};
use sky_render::camera::CameraPreset;
use sky_ui::icon::{Icon, icon_text_button};
use sky_ui::widgets::{fold, hint, scroll_body, text_row, toggle_row};

#[derive(Default)]
pub struct Spots {
    renaming: Option<(usize, String)>,
    game: GameCameras,
}

/// Puts the camera where the game has it.
pub fn use_spot(stage: &mut Stage, scene: &Scene, s: &CameraSpot) -> bool {
    let Some(origin) = scene.level.as_ref().and_then(|l| l.origin) else { return false };
    look_through(&mut stage.camera, origin, s);
    true
}

impl Spots {
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        scroll_body(ui, "spots", |ui| {
            stage.lens_rows(ui);
            toggle_row(ui, "Turn slowly by itself", &mut stage.camera.auto_rotate);
            ui.horizontal(|ui| {
                if icon_text_button(ui, Icon::Bookmark, "Save this view").clicked() {
                    let scene = cx.session.project.scene_mut();
                    let name = (1..).map(|n| format!("View {n}")).find(|n| !scene.bookmarks.iter().any(|b| &b.name == n)).unwrap_or_default();
                    scene.bookmarks.push(CameraShotDef { name, camera: saved_camera(&stage.camera) });
                }
                if icon_text_button(ui, Icon::Film, "Make a shot").on_hover_text("Adds a film shot that starts from this view").clicked() {
                    cx.act(Action::ShotFromView);
                }
            });
            fold(ui, "Saved views", true, |ui| self.saved(ui, cx, stage));
            fold(ui, "Angles on the kid", true, |ui| {
                ui.columns(2, |cols| {
                    for (i, p) in CameraPreset::ALL.into_iter().enumerate() {
                        let ui = &mut cols[i % 2];
                        if ui.add_sized([ui.available_width(), 24.0], egui::Button::new(preset_label(p))).clicked() {
                            stage.use_angle(p, cx.session.project.scene());
                        }
                    }
                });
            });
            let scene = cx.session.project.scene();
            if let Some(s) = self.game.show(ui, cx, stage.set().is_ready(), scene) {
                use_spot(stage, scene, &s);
            }
        });
    }

    fn saved(&mut self, ui: &mut egui::Ui, cx: &mut Cx, stage: &mut Stage) {
        let scene = cx.session.project.scene_mut();
        if scene.bookmarks.is_empty() {
            hint(ui, "Views you save are kept with the scene. Click one to fly there.");
        }
        let mut gone = None;
        for i in 0..scene.bookmarks.len() {
            if let Some((at, name)) = &mut self.renaming
                && *at == i
            {
                let r = ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY));
                r.request_focus();
                if r.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    if !name.trim().is_empty() {
                        scene.bookmarks[i].name = name.trim().to_owned();
                    }
                    self.renaming = None;
                }
                continue;
            }
            let r = text_row(ui, false, Some(Icon::Bookmark), &scene.bookmarks[i].name, "");
            if r.clicked() {
                stage.camera = camera_of(&scene.bookmarks[i].camera);
            }
            r.context_menu(|ui| {
                if ui.button("Rename").clicked() {
                    self.renaming = Some((i, scene.bookmarks[i].name.clone()));
                }
                if ui.button("Replace with this view").clicked() {
                    scene.bookmarks[i].camera = saved_camera(&stage.camera);
                }
                if ui.button("Delete").clicked() {
                    gone = Some(i);
                }
            });
            r.on_hover_text("Click to go there. Right-click to rename, replace or delete.");
        }
        if let Some(i) = gone {
            scene.bookmarks.remove(i);
            self.renaming = None;
        }
    }
}

/// The cameras the game's artists placed in a level, to look through.
#[derive(Default)]
pub struct GameCameras {
    /// The level listed and its spots, as indices into `World::camera_spots`.
    of: Option<(String, Vec<usize>)>,
}

impl GameCameras {
    /// Lists those of `scene`'s level. Returns the one that was clicked.
    pub fn show(&mut self, ui: &mut egui::Ui, cx: &Cx, stage_ready: bool, scene: &Scene) -> Option<CameraSpot> {
        let (Some(level), Some(world)) = (&scene.level, &cx.lib.world) else { return None };
        if self.of.as_ref().is_none_or(|(id, _)| *id != level.id) {
            let mut list: Vec<usize> = (0..world.camera_spots.len()).filter(|&i| world.camera_spots[i].level == level.id).collect();
            list.sort_by(|&a, &b| {
                let (a, b) = (&world.camera_spots[a], &world.camera_spots[b]);
                (a.kind, &a.label).cmp(&(b.kind, &b.label))
            });
            self.of = Some((level.id.clone(), list));
        }
        let (_, list) = self.of.as_ref()?;
        if list.is_empty() {
            return None;
        }
        let ready = stage_ready && level.origin.is_some();
        let mut out = None;
        fold(ui, "The game's own cameras", true, |ui| {
            for kind in SpotKind::ALL {
                let of_kind: Vec<&CameraSpot> = list.iter().map(|&i| &world.camera_spots[i]).filter(|s| s.kind == kind).collect();
                if of_kind.is_empty() {
                    continue;
                }
                fold(ui, &format!("{} ({})", plural(kind), of_kind.len()), kind == SpotKind::Shrine, |ui| {
                    ui.add_enabled_ui(ready, |ui| {
                        for (n, s) in of_kind.iter().enumerate() {
                            // Cut scene cameras have no names of their own.
                            let name = if kind == SpotKind::CutScene { format!("Camera {}", n + 1) } else { s.label.clone() };
                            let mm = s.lens.map_or(String::new(), |l| format!("{:.0} mm", l.millimetres()));
                            if text_row(ui, false, Some(Icon::Camera), &name, &mm).clicked() {
                                out = Some((*s).clone());
                            }
                        }
                    });
                });
            }
        });
        out
    }
}

fn plural(k: SpotKind) -> &'static str {
    match k {
        SpotKind::Shrine => "Overlooks",
        SpotKind::Spirit => "Spirits",
        SpotKind::Meditation => "Meditation circles",
        SpotKind::Bench => "Benches",
        SpotKind::Memory => "Memory crystals",
        SpotKind::CutScene => "Cut scenes",
    }
}
