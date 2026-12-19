//! All screen drawing for the pure-Rust egui app. Every panel reads the real
//! backend snapshots held in [`App`] and renders honest empty states when
//! there is no data yet.

use crate::app::{App, EditMode, StyleChoice, ViewMode};
use crate::palette::{self, BlockFace};
use crate::renderer::MobLabel;
use crate::theme::*;
use baritone_orchestrator_core::instructions::{
    Instruction, InstructionKind, InstructionStatus, InstructionTarget,
};
use baritone_orchestrator_core::mobs::{MobCategory, NearbyMob};
use baritone_orchestrator_core::vitals::Vitals;
use baritone_orchestrator_core::world_cache::WorldSummary;
use baritone_orchestrator_core::ConnectionStatus;
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Pos2, Rect,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};

const PALETTE_LIMIT: usize = 120;

pub fn draw(app: &mut App, ctx: &egui::Context) {
    titlebar(app, ctx);

    egui::SidePanel::left("rail")
        .exact_width(RAIL_W)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(BG_PANEL)
                .inner_margin(Margin::symmetric(8, 8)),
        )
        .show(ctx, |ui| rail(app, ui));

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_BASE))
        .show(ctx, |ui| match app.view {
            ViewMode::Viewer => view_viewer(app, ui),
            ViewMode::Editor => view_editor(app, ui),
            ViewMode::Fila => view_fila(app, ui),
            ViewMode::Armazem => view_armazem(app, ui),
            ViewMode::Config => view_config(app, ui),
            ViewMode::Jogar => view_jogar(app, ui),
        });
}

/* ---------- Titlebar ---------- */

fn titlebar(app: &mut App, ctx: &egui::Context) {
    egui::TopBottomPanel::top("titlebar")
        .exact_height(TITLEBAR_H)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(BG_PANEL)
                .inner_margin(Margin::symmetric(0, 0))
                .stroke(Stroke::new(1.0_f32, BORDER)),
        )
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            let drag = ui.interact(rect, egui::Id::new("titlebar_drag"), Sense::click_and_drag());
            if drag.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            if drag.double_clicked() {
                let maximized = ctx
                    .input(|i| i.viewport().maximized)
                    .unwrap_or(false);
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
            ui.painter().text(
                Pos2::new(rect.left() + 12.0, rect.center().y),
                Align2::LEFT_CENTER,
                "Baritone Orchestrator",
                FontId::new(12.0, FontFamily::Proportional),
                TEXT2,
            );

            let btn_w = 42.0;
            let h = TITLEBAR_H;
            let close_rect = Rect::from_min_size(
                Pos2::new(rect.right() - btn_w, rect.top()),
                Vec2::new(btn_w, h),
            );
            let max_rect = close_rect.translate(Vec2::new(-btn_w, 0.0));
            let min_rect = max_rect.translate(Vec2::new(-btn_w, 0.0));

            let close = ui.put(
                close_rect,
                egui::Button::new(RichText::new("✕").color(TEXT3).size(12.0))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE),
            );
            if close.clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            let maximize = ui.put(
                max_rect,
                egui::Button::new(RichText::new("□").color(TEXT3).size(12.0))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE),
            );
            if maximize.clicked() {
                let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            }
            let minimize = ui.put(
                min_rect,
                egui::Button::new(RichText::new("–").color(TEXT3).size(12.0))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE),
            );
            if minimize.clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        });
    let _ = app;
}

/* ---------- Rail ---------- */

fn rail(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 4.0;
    for mode in ViewMode::ALL {
        let active = app.view == mode;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(40.0, 40.0), Sense::click());
        let response = response.on_hover_text(mode.title());
        let hovered = response.hovered();
        let fill = if active {
            TEAL_DIM
        } else if hovered {
            BG_PANEL2
        } else {
            Color32::TRANSPARENT
        };
        let border = if active {
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(0x5e, 0xea, 0xd4, 90))
        } else {
            Stroke::NONE
        };
        let color = if active {
            TEAL
        } else if hovered {
            TEXT2
        } else {
            TEXT3
        };
        ui.painter()
            .rect(rect, CornerRadius::same(6), fill, border, StrokeKind::Inside);
        draw_rail_icon(ui.painter(), rect, mode, color);
        if response.clicked() {
            app.set_view(mode);
        }
        ui.add_space(0.0);
    }
}

fn draw_rail_icon(painter: &egui::Painter, rect: Rect, mode: ViewMode, color: Color32) {
    let center = rect.center();
    let s = Stroke::new(1.5_f32, color);
    match mode {
        ViewMode::Viewer => {
            for (dx, dy) in [(-7.0, -7.0), (1.5, -7.0), (-7.0, 1.5), (1.5, 1.5)] {
                painter.rect_stroke(
                    Rect::from_min_size(center + Vec2::new(dx, dy), Vec2::new(5.5, 5.5)),
                    CornerRadius::same(1),
                    s,
                    StrokeKind::Inside,
                );
            }
        }
        ViewMode::Editor => {
            painter.line_segment(
                [center + Vec2::new(7.0, -8.0), center + Vec2::new(-6.0, 5.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(-6.0, 5.0), center + Vec2::new(-8.0, 8.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(-8.0, 8.0), center + Vec2::new(-4.0, 7.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(3.0, -6.0), center + Vec2::new(6.0, -3.0)],
                s,
            );
        }
        ViewMode::Fila => {
            for dy in [-6.0, 0.0, 6.0] {
                painter.line_segment(
                    [center + Vec2::new(-7.0, dy), center + Vec2::new(7.0, dy)],
                    s,
                );
            }
        }
        ViewMode::Armazem => {
            painter.line_segment(
                [center + Vec2::new(-8.0, -2.0), center + Vec2::new(0.0, -7.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, -7.0), center + Vec2::new(8.0, -2.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(8.0, -2.0), center + Vec2::new(0.0, 3.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, 3.0), center + Vec2::new(-8.0, -2.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(-8.0, -2.0), center + Vec2::new(-8.0, 6.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(8.0, -2.0), center + Vec2::new(8.0, 6.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(-8.0, 6.0), center + Vec2::new(0.0, 9.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(0.0, 9.0), center + Vec2::new(8.0, 6.0)],
                s,
            );
        }
        ViewMode::Config => {
            painter.circle_stroke(center, 3.5, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let dir = Vec2::new(a.cos(), a.sin());
                painter.line_segment([center + dir * 5.5, center + dir * 8.0], s);
            }
        }
        ViewMode::Jogar => {
            painter.line_segment(
                [center + Vec2::new(-5.0, -8.0), center + Vec2::new(-5.0, 8.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(-5.0, 8.0), center + Vec2::new(8.0, 0.0)],
                s,
            );
            painter.line_segment(
                [center + Vec2::new(8.0, 0.0), center + Vec2::new(-5.0, -8.0)],
                s,
            );
        }
    }
}

/* ---------- Viewer ---------- */

fn view_viewer(app: &mut App, ui: &mut Ui) {
    egui::SidePanel::right("viewer_queue_panel")
        .exact_width(SIDE_W)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(BG_PANEL))
        .show_inside(ui, |ui| queue_panel(app, ui, "viewer"));
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_BASE))
        .show_inside(ui, |ui| viewer_canvas(app, ui));
}

fn viewer_canvas(app: &mut App, ui: &mut Ui) {
    let size = ui.available_size();
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, BG_BASE);

    let has_world = app.world.chunks_explored > 0;
    if !app.status.connected && !has_world {
        app.popup_rect = None;
        let centre = rect.center();
        let width = 420.0_f32.min(rect.width() - 40.0);
        let left = centre.x - width / 2.0;
        painter.text(
            Pos2::new(centre.x, centre.y - 54.0),
            Align2::CENTER_CENTER,
            "Nada carregado ainda",
            FontId::new(16.0, FontFamily::Proportional),
            TEXT,
        );
        let detail = "O addon Java ainda não conectou e não há mundo em cache no disco. Depois da primeira sessão com o jogo aberto, o mundo explorado fica salvo e aparece aqui mesmo com o jogo fechado.";
        let galley = painter.layout(
            detail.to_string(),
            FontId::new(12.0, FontFamily::Proportional),
            TEXT3,
            width,
        );
        painter.galley(
            Pos2::new(left, centre.y - 26.0),
            galley.clone(),
            TEXT3,
        );
        painter.text(
            Pos2::new(centre.x, centre.y - 26.0 + galley.size().y + 18.0),
            Align2::CENTER_CENTER,
            "socket: aguardando o addon Java",
            FontId::new(11.0, FontFamily::Monospace),
            TEXT3,
        );
        return;
    }

    if app.viewer.is_none() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Renderizador 3D indisponível (wgpu não inicializado)",
            FontId::new(15.0, FontFamily::Proportional),
            TEXT,
        );
        return;
    }

    // Camera input (orbit/pan/zoom/fly) before rendering the frame so the
    // gesture shows up immediately.
    let drag = response.drag_motion();
    let scroll = if response.hovered() {
        ui.input(|i| i.smooth_scroll_delta.y)
    } else {
        0.0
    };
    let (primary_down, middle_down, secondary_down) = ui.input(|i| {
        (
            i.pointer.button_down(egui::PointerButton::Primary),
            i.pointer.button_down(egui::PointerButton::Middle),
            i.pointer.button_down(egui::PointerButton::Secondary),
        )
    });
    let keyboard_allowed = !ui.ctx().wants_keyboard_input();
    let (axis_f, axis_r, axis_u, turbo, precise, focus_pressed, escape_pressed) =
        if keyboard_allowed {
            ui.input(|i| {
                let f = (i.key_down(egui::Key::W) || i.key_down(egui::Key::ArrowUp)) as i32
                    - (i.key_down(egui::Key::S) || i.key_down(egui::Key::ArrowDown)) as i32;
                let r = (i.key_down(egui::Key::D) || i.key_down(egui::Key::ArrowRight)) as i32
                    - (i.key_down(egui::Key::A) || i.key_down(egui::Key::ArrowLeft)) as i32;
                let u = (i.key_down(egui::Key::E) || i.key_down(egui::Key::Space)) as i32
                    - i.key_down(egui::Key::Q) as i32;
                (
                    f as f32,
                    r as f32,
                    u as f32,
                    i.modifiers.shift,
                    i.modifiers.alt,
                    i.key_pressed(egui::Key::F),
                    i.key_pressed(egui::Key::Escape),
                )
            })
        } else {
            (0.0, 0.0, 0.0, false, false, false, false)
        };
    if let Some(viewer) = app.viewer.as_mut() {
        if drag != egui::Vec2::ZERO {
            if middle_down || secondary_down {
                viewer.pan(drag.x, drag.y);
            } else if primary_down {
                viewer.orbit(drag.x, drag.y);
            }
        }
        if scroll != 0.0 {
            viewer.zoom(scroll);
        }
        viewer.move_camera(app.frame_dt, axis_f, axis_r, axis_u, turbo, precise);
        if focus_pressed {
            viewer.focus_bot();
        }
        if escape_pressed {
            viewer.set_target_block(None);
        }
    }

    let pixels_per_point = ui.ctx().pixels_per_point();
    let pixel_ratio_cap = app
        .viewer
        .as_ref()
        .map(|v| v.max_pixel_ratio())
        .unwrap_or(1.0);
    let scale = pixels_per_point.min(pixel_ratio_cap).max(0.5);
    let pixel_w = (rect.width() * scale).round().max(1.0) as u32;
    let pixel_h = (rect.height() * scale).round().max(1.0) as u32;
    let unfocused = !ui.input(|i| i.focused);
    let mesh_budget = app
        .viewer
        .as_ref()
        .map(|v| {
            if unfocused && v.unfocused_fps() > 0 {
                2.0
            } else {
                v.mesh_budget_ms()
            }
        })
        .unwrap_or(8.0);
    let texture = app
        .viewer
        .as_mut()
        .and_then(|v| v.frame(pixel_w, pixel_h, mesh_budget));
    if let Some(texture_id) = texture {
        painter.image(
            texture_id,
            rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Renderizador 3D indisponível",
            FontId::new(15.0, FontFamily::Proportional),
            TEXT,
        );
    }

    // Click on the terrain picks the target block; clicking the sky clears it.
    if response.clicked_by(egui::PointerButton::Primary) {
        let popped = app
            .popup_rect
            .map(|r| {
                response
                    .interact_pointer_pos()
                    .map(|p| r.contains(p))
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if !popped {
            if let Some(pointer) = response.interact_pointer_pos() {
                let ndc = glam::Vec2::new(
                    ((pointer.x - rect.left()) / rect.width()) * 2.0 - 1.0,
                    -((pointer.y - rect.top()) / rect.height()) * 2.0 + 1.0,
                );
                let picked = app
                    .viewer
                    .as_ref()
                    .and_then(|v| v.pick_block_ndc(ndc))
                    .map(|hit| hit.pos);
                if let Some(viewer) = app.viewer.as_mut() {
                    viewer.set_target_block(picked);
                }
            }
        }
    }

    // Bot coordinate label above the player marker.
    let bot_label = app.viewer.as_ref().and_then(|viewer| {
        let bot = viewer.bot_pos()?;
        let ndc = viewer.project_ndc(bot + glam::Vec3::Y * 2.25)?;
        Some((ndc, bot))
    });
    if let Some((ndc, bot)) = bot_label {
        let screen = ndc_to_screen(rect, ndc) + egui::vec2(16.0, -6.0);
        let text = format!(
            "{}, {}, {}",
            bot.x.round() as i32,
            bot.y.round() as i32,
            bot.z.round() as i32
        );
        let galley = painter.layout_no_wrap(text, FontId::new(11.0, FontFamily::Monospace), TEXT2);
        let bg = Rect::from_min_size(
            screen,
            galley.size() + egui::vec2(12.0, 4.0),
        );
        painter.rect_filled(
            bg,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(10, 12, 15, 178),
        );
        painter.galley(screen + egui::vec2(6.0, 2.0), galley, TEXT2);
    }

    let mob_labels = app
        .viewer
        .as_ref()
        .map(|viewer| viewer.mob_labels())
        .unwrap_or_default();
    draw_mob_labels(&painter, rect, &mob_labels);

    draw_mobs_panel(&painter, rect, app.mobs.as_ref());
    draw_progress_chip(&painter, rect, &app.status, &app.world);
    draw_hud(&painter, rect, app.vitals.as_ref());
    draw_target_popup(app, ui.ctx(), rect);
}

fn ndc_to_screen(rect: Rect, ndc: glam::Vec2) -> Pos2 {
    Pos2::new(
        rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
        rect.top() + (-ndc.y * 0.5 + 0.5) * rect.height(),
    )
}

/// Projected labels above the mobs drawn by the viewer: name, distance and
/// health (hostile mobs use the danger token on the name and border, like
/// the mob panel). Anchor is the bottom-center of the label box.
fn draw_mob_labels(painter: &egui::Painter, rect: Rect, labels: &[MobLabel]) {
    for label in labels {
        let anchor = ndc_to_screen(rect, label.ndc);
        if !rect.expand(120.0).contains(anchor) {
            continue;
        }
        let hostile = label.category == MobCategory::Hostile;
        let name_color = if hostile { DANGER } else { TEXT2 };
        let border = if hostile { DANGER } else { BORDER2 };
        let name_galley =
            painter.layout_no_wrap(label.name.clone(), FontId::new(10.0, FontFamily::Proportional), name_color);
        let meta_galley =
            painter.layout_no_wrap(label.meta.clone(), FontId::new(9.0, FontFamily::Proportional), TEXT3);
        let name_size = name_galley.size();
        let meta_size = meta_galley.size();
        let pad_x = 6.0_f32;
        let pad_y = 2.0_f32;
        let gap = 1.0_f32;
        let width = name_size.x.max(meta_size.x) + pad_x * 2.0;
        let height = name_size.y + gap + meta_size.y + pad_y * 2.0;
        let bg = Rect::from_min_max(
            Pos2::new(anchor.x - width * 0.5, anchor.y - height),
            Pos2::new(anchor.x + width * 0.5, anchor.y),
        );
        painter.rect_filled(
            bg,
            CornerRadius::same(4),
            Color32::from_rgba_unmultiplied(10, 12, 15, 179),
        );
        painter.rect_stroke(
            bg,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        painter.galley(
            Pos2::new(bg.center().x - name_size.x * 0.5, bg.top() + pad_y),
            name_galley,
            name_color,
        );
        painter.galley(
            Pos2::new(
                bg.center().x - meta_size.x * 0.5,
                bg.top() + pad_y + name_size.y + gap,
            ),
            meta_galley,
            TEXT3,
        );
    }
}

fn pointer_ndc(rect: Rect, pos: Pos2) -> glam::Vec2 {
    glam::Vec2::new(
        ((pos.x - rect.left()) / rect.width()) * 2.0 - 1.0,
        -((pos.y - rect.top()) / rect.height()) * 2.0 + 1.0,
    )
}

fn draw_target_popup(app: &mut App, ctx: &egui::Context, canvas_rect: Rect) {
    let projected = app.viewer.as_ref().and_then(|viewer| {
        let block = viewer.target_block()?;
        let center = glam::Vec3::new(
            block.x as f32 + 0.5,
            block.y as f32 + 0.5,
            block.z as f32 + 0.5,
        );
        let ndc = viewer.project_ndc(center)?;
        Some((block, ndc_to_screen(canvas_rect, ndc) - egui::vec2(0.0, 12.0)))
    });
    let Some((block, anchor)) = projected else {
        app.popup_rect = None;
        return;
    };

    let mut travel = false;
    let mut explore = false;
    let mut dismiss = false;
    let area = egui::Area::new(egui::Id::new("target_popup"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(anchor)
        .constrain(true)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(BG_PANEL)
                .stroke(Stroke::new(1.0_f32, AMBER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(mono(format!("{}, {}, {}", block.x, block.y, block.z)).color(TEXT));
                    ui.horizontal(|ui| {
                        text_input(ui, &mut app.target_radius, "raio 256", 88.0);
                        egui::ComboBox::from_id_salt("target_style")
                            .selected_text(app.target_style.label())
                            .width(98.0)
                            .show_ui(ui, |ui| {
                                for style in [
                                    StyleChoice::Auto,
                                    StyleChoice::Circles,
                                    StyleChoice::Zigzag,
                                ] {
                                    ui.selectable_value(
                                        &mut app.target_style,
                                        style,
                                        style.label(),
                                    );
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        let travel_btn = egui::Button::new(
                            RichText::new("Ir para").color(AMBER).size(12.0).strong(),
                        )
                        .fill(AMBER_DIM)
                        .stroke(Stroke::new(1.0_f32, AMBER))
                        .corner_radius(CornerRadius::same(6));
                        if ui.add(travel_btn).clicked() {
                            travel = true;
                        }
                        if ghost_button(ui, "Explorar daqui").clicked() {
                            explore = true;
                        }
                        if flat_button(ui, "×").clicked() {
                            dismiss = true;
                        }
                    });
                });
        });
    app.popup_rect = Some(area.response.rect);

    if dismiss {
        if let Some(viewer) = app.viewer.as_mut() {
            viewer.set_target_block(None);
        }
        app.popup_rect = None;
        return;
    }
    if travel {
        app.push_queue(
            InstructionKind::TravelTo,
            Some(InstructionTarget {
                x: block.x,
                z: block.z,
            }),
            None,
        );
        if app.queue_error.is_none() {
            if let Some(viewer) = app.viewer.as_mut() {
                viewer.set_target_block(None);
            }
            app.popup_rect = None;
        }
    }
    if explore {
        let explore = App::explore_params_raw(&app.target_radius, app.target_style);
        app.push_queue(
            InstructionKind::Explore,
            Some(InstructionTarget {
                x: block.x,
                z: block.z,
            }),
            explore,
        );
        if app.queue_error.is_none() {
            if let Some(viewer) = app.viewer.as_mut() {
                viewer.set_target_block(None);
            }
            app.popup_rect = None;
        }
    }
}

fn draw_progress_chip(
    painter: &egui::Painter,
    rect: Rect,
    status: &ConnectionStatus,
    world: &WorldSummary,
) {
    let (text, progress) = if !status.connected {
        (format!("{} chunks em cache", world.chunks_explored), None)
    } else if world.chunks_total_estimate > 0 {
        let pct = ((world.chunks_explored as f32 / world.chunks_total_estimate as f32) * 100.0)
            .round() as u32;
        (
            format!(
                "{}% · {} / {} chunks",
                pct, world.chunks_explored, world.chunks_total_estimate
            ),
            Some(pct as f32 / 100.0),
        )
    } else {
        (format!("{} chunks vistos", world.chunks_explored), None)
    };
    let font = FontId::new(11.0, FontFamily::Monospace);
    let text_galley = painter.layout_no_wrap(text.clone(), font.clone(), TEXT2);
    let bar_w = if progress.is_some() { 80.0 } else { 0.0 };
    let gap = if progress.is_some() { 10.0 } else { 0.0 };
    let width = 24.0 + bar_w + gap + text_galley.size().x;
    let height = 30.0;
    let panel = Rect::from_min_size(
        Pos2::new(rect.right() - 14.0 - width, rect.top() + 14.0),
        Vec2::new(width, height),
    );
    painter.rect(
        panel,
        CornerRadius::same(10),
        BG_PANEL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let mut x = panel.left() + 12.0;
    if let Some(progress) = progress {
        let bar = Rect::from_min_size(
            Pos2::new(x, panel.center().y - 2.0),
            Vec2::new(bar_w, 4.0),
        );
        painter.rect_filled(bar, CornerRadius::same(2), BORDER2);
        let fill = Rect::from_min_size(bar.min, Vec2::new(bar_w * progress.clamp(0.0, 1.0), 4.0));
        painter.rect_filled(fill, CornerRadius::same(2), TEAL);
        x += bar_w + gap;
    }
    painter.text(
        Pos2::new(x, panel.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        TEXT2,
    );
}

fn draw_mobs_panel(painter: &egui::Painter, rect: Rect, snapshot: Option<&baritone_orchestrator_core::mobs::MobSnapshot>) {
    let Some(snapshot) = snapshot else {
        return;
    };
    let mut ordered: Vec<&NearbyMob> = snapshot.mobs.iter().collect();
    ordered.sort_by(|a, b| {
        let a_hostile = (a.category == MobCategory::Hostile) as i32;
        let b_hostile = (b.category == MobCategory::Hostile) as i32;
        b_hostile
            .cmp(&a_hostile)
            .then_with(|| a.distance.partial_cmp(&b.distance).unwrap_or(std::cmp::Ordering::Equal))
    });
    let shown = &ordered[..ordered.len().min(6)];
    let hostiles = snapshot
        .mobs
        .iter()
        .filter(|mob| mob.category == MobCategory::Hostile)
        .count();
    let width = 228.0;
    let rows = if snapshot.mobs.is_empty() { 1 } else { shown.len() + if ordered.len() > shown.len() { 1 } else { 0 } };
    let height = 30.0 + rows as f32 * 17.0 + 8.0;
    let panel = Rect::from_min_size(
        Pos2::new(rect.left() + 14.0, rect.top() + 14.0),
        Vec2::new(width, height),
    );
    painter.rect(
        panel,
        CornerRadius::same(10),
        BG_PANEL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let header_y = panel.top() + 15.0;
    painter.text(
        Pos2::new(panel.left() + 10.0, header_y),
        Align2::LEFT_CENTER,
        "mobs",
        FontId::new(11.0, FontFamily::Proportional),
        TEXT2,
    );
    let count_text = if snapshot.mobs.is_empty() {
        "0".to_string()
    } else if hostiles > 0 {
        format!("{} · {} hostis", snapshot.mobs.len(), hostiles)
    } else {
        snapshot.mobs.len().to_string()
    };
    painter.text(
        Pos2::new(panel.right() - 10.0, header_y),
        Align2::RIGHT_CENTER,
        count_text,
        FontId::new(10.0, FontFamily::Monospace),
        TEXT3,
    );

    if snapshot.mobs.is_empty() {
        painter.text(
            Pos2::new(panel.left() + 10.0, panel.top() + 34.0),
            Align2::LEFT_CENTER,
            format!("Nenhum mob num raio de {} blocos.", snapshot.radius.round()),
            FontId::new(11.0, FontFamily::Proportional),
            TEXT3,
        );
        return;
    }

    let mut y = panel.top() + 34.0;
    for mob in shown {
        let dot_color = if mob.category == MobCategory::Hostile {
            DANGER
        } else {
            BORDER2
        };
        painter.circle_filled(Pos2::new(panel.left() + 13.0, y), 3.0, dot_color);
        let name = truncate(&mob.name, 22);
        painter.text(
            Pos2::new(panel.left() + 22.0, y),
            Align2::LEFT_CENTER,
            name,
            FontId::new(11.0, FontFamily::Proportional),
            if mob.category == MobCategory::Hostile { TEXT } else { TEXT2 },
        );
        let meta = format!("{} · {} m", mob_category_label(mob.category), mob.distance.round());
        painter.text(
            Pos2::new(panel.right() - 10.0, y),
            Align2::RIGHT_CENTER,
            meta,
            FontId::new(10.0, FontFamily::Monospace),
            TEXT3,
        );
        y += 17.0;
    }
    if ordered.len() > shown.len() {
        painter.text(
            Pos2::new(panel.left() + 10.0, y),
            Align2::LEFT_CENTER,
            format!("+{} mobs", ordered.len() - shown.len()),
            FontId::new(10.0, FontFamily::Monospace),
            TEXT3,
        );
    }
}

fn mob_category_label(category: MobCategory) -> &'static str {
    match category {
        MobCategory::Hostile => "hostil",
        MobCategory::Neutral => "neutro",
        MobCategory::Passive => "passivo",
        MobCategory::Other => "outro",
    }
}

fn truncate(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut out: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn draw_hud(painter: &egui::Painter, rect: Rect, vitals: Option<&Vitals>) {
    let panel_w = 360.0;
    let panel_h = 58.0;
    let panel = Rect::from_min_size(
        Pos2::new(rect.left() + 14.0, rect.bottom() - 14.0 - panel_h),
        Vec2::new(panel_w, panel_h),
    );
    painter.rect(
        panel,
        CornerRadius::same(10),
        BG_PANEL,
        Stroke::new(1.0_f32, BORDER),
        StrokeKind::Inside,
    );
    let col_w = 108.0;
    let gap = 8.0;
    let top = panel.top() + 10.0;
    for (index, label) in ["vida", "fome", "armadura"].iter().enumerate() {
        let x = panel.left() + 12.0 + index as f32 * (col_w + gap);
        painter.text(
            Pos2::new(x, top + 4.0),
            Align2::LEFT_CENTER,
            label.to_uppercase(),
            FontId::new(10.0, FontFamily::Proportional),
            TEXT3,
        );
        match vitals {
            None => {
                painter.text(
                    Pos2::new(x, top + 28.0),
                    Align2::LEFT_CENTER,
                    "-",
                    FontId::new(11.0, FontFamily::Monospace),
                    TEXT2,
                );
            }
            Some(vitals) => match index {
                0 => {
                    let pct = if vitals.max_health > 0.0 {
                        (vitals.health / vitals.max_health).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    draw_stat_bar(painter, x, top + 24.0, 64.0, pct, DANGER);
                    painter.text(
                        Pos2::new(x + 68.0, top + 27.0),
                        Align2::LEFT_CENTER,
                        format!("{:.0}/{:.0}", vitals.health, vitals.max_health),
                        FontId::new(11.0, FontFamily::Monospace),
                        TEXT2,
                    );
                }
                1 => {
                    let pct = (vitals.hunger as f32 / 20.0).clamp(0.0, 1.0);
                    draw_stat_bar(painter, x, top + 24.0, 64.0, pct, AMBER);
                    painter.text(
                        Pos2::new(x + 68.0, top + 27.0),
                        Align2::LEFT_CENTER,
                        format!("{}/20", vitals.hunger),
                        FontId::new(11.0, FontFamily::Monospace),
                        TEXT2,
                    );
                }
                _ => {
                    for (i, piece) in vitals.armor_pieces.iter().enumerate() {
                        let pip = Rect::from_min_size(
                            Pos2::new(x + i as f32 * 9.0, top + 24.0),
                            Vec2::new(6.0, 6.0),
                        );
                        let color = match piece {
                            None => BORDER2,
                            Some(piece) => {
                                let pct = piece.durability_pct * 100.0;
                                if pct > 50.0 {
                                    SUCCESS
                                } else if pct >= 20.0 {
                                    AMBER
                                } else {
                                    DANGER
                                }
                            }
                        };
                        painter.rect_filled(pip, CornerRadius::same(2), color);
                    }
                }
            },
        }
    }
}

fn draw_stat_bar(painter: &egui::Painter, x: f32, y: f32, width: f32, progress: f32, color: Color32) {
    let track = Rect::from_min_size(Pos2::new(x, y), Vec2::new(width, 5.0));
    painter.rect_filled(track, CornerRadius::same(3), BORDER2);
    if progress > 0.0 {
        painter.rect_filled(
            Rect::from_min_size(track.min, Vec2::new(width * progress, 5.0)),
            CornerRadius::same(3),
            color,
        );
    }
}

/* ---------- Queue panel / full view ---------- */

fn view_fila(app: &mut App, ui: &mut Ui) {
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_PANEL))
        .show_inside(ui, |ui| {
            queue_panel_contents(app, ui, "full", true);
        });
}

fn queue_panel(app: &mut App, ui: &mut Ui, id_salt: &str) {
    queue_panel_contents(app, ui, id_salt, false);
}

fn queue_panel_contents(app: &mut App, ui: &mut Ui, id_salt: &str, full: bool) {
    let visible = app.visible_queue();
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(width, 44.0),
        Layout::top_down(Align::Min),
        |ui| {
            ui.horizontal(|ui| {
                ui.label(heading(if full { "Fila de instruções" } else { "Fila" }));
                right_aligned(ui, |ui| {
                    ui.label(mono(visible.len().to_string()).color(TEXT3));
                });
            });
        },
    );
    rule(ui);
    ui.add_space(4.0);

    // Composer (two rows of real controls from the old UI).
    let mut composer = if full {
        app.composer_full.clone()
    } else {
        app.composer_side.clone()
    };
    let mut submit_travel = false;
    let mut submit_explore = false;
    ui.horizontal(|ui| {
        let x = text_input(ui, &mut composer.x, "x", 62.0);
        if x.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            submit_travel = true;
        }
        let z = text_input(ui, &mut composer.z, "z", 62.0);
        if z.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            submit_travel = true;
        }
        if button(ui, "Ir para").clicked() {
            submit_travel = true;
        }
    });
    ui.horizontal(|ui| {
        text_input(ui, &mut composer.radius, "raio 256", 72.0);
        egui::ComboBox::from_id_salt(format!("style_{id_salt}"))
            .selected_text(composer.style.label())
            .width(98.0)
            .show_ui(ui, |ui| {
                for style in [StyleChoice::Auto, StyleChoice::Circles, StyleChoice::Zigzag] {
                    ui.selectable_value(&mut composer.style, style, style.label());
                }
            });
        if ghost_button(ui, "Explorar").clicked() {
            submit_explore = true;
        }
    });
    ui.label(muted(
        "clique no terreno pra mirar um destino · Explorar usa o raio/estilo",
    ));
    if full {
        app.composer_full = composer.clone();
    } else {
        app.composer_side = composer.clone();
    }
    if submit_travel {
        let x_raw = composer.x.trim().to_string();
        let z_raw = composer.z.trim().to_string();
        if let (Ok(x), Ok(z)) = (x_raw.parse::<i32>(), z_raw.parse::<i32>()) {
            if !x_raw.is_empty() && !z_raw.is_empty() {
                app.push_queue(
                    InstructionKind::TravelTo,
                    Some(InstructionTarget { x, z }),
                    None,
                );
            }
        }
    }
    if submit_explore {
        let target = app
            .world
            .bot_pos
            .or(app.world.last_bot_pos)
            .map(|pos| InstructionTarget { x: pos.x, z: pos.z });
        let explore = App::explore_params(&composer);
        app.push_queue(InstructionKind::Explore, target, explore);
    }
    if let Some(err) = &app.queue_error {
        ui.label(RichText::new(err.clone()).color(DANGER).size(12.0));
    }
    rule(ui);
    ui.add_space(2.0);

    let list_height = if full {
        (ui.available_height() - 80.0).max(120.0)
    } else if app.totals.is_empty() {
        (ui.available_height() - 40.0).max(120.0)
    } else {
        (ui.available_height() - 150.0).max(120.0)
    };
    ScrollArea::vertical()
        .id_salt(format!("queue_scroll_{id_salt}"))
        .max_height(list_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if visible.is_empty() {
                card_frame().show(ui, |ui| {
                    ui.label(RichText::new("Fila vazia").color(TEXT).size(13.0).strong());
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(
                            "Clique num bloco do terreno pra mirar um destino (\"Ir para\" ou \"Explorar daqui\"), ou digite as coordenadas x/z acima. O addon executa com o pathing do Baritone e devolve status/progresso. Resolução automática de dependências (baú/craft) ainda não está ligada.",
                        )
                        .color(TEXT3)
                        .size(12.0),
                    );
                });
            } else {
                for item in &visible {
                    queue_card(app, ui, item);
                }
            }
        });

    if !full {
        ui.add_space(6.0);
        rule(ui);
        ui.add_space(4.0);
        draw_storage_footer(app, ui);
    }
}

fn queue_card(app: &mut App, ui: &mut Ui, item: &Instruction) {
    let border_color = match item.status {
        InstructionStatus::Active => TEAL,
        InstructionStatus::Queued => BORDER2,
        InstructionStatus::Done => SUCCESS,
        InstructionStatus::Paused => AMBER,
        InstructionStatus::Failed => DANGER,
        InstructionStatus::Canceled => TEXT3,
    };
    let cancellable = matches!(item.status, InstructionStatus::Queued | InstructionStatus::Active);
    let show_bar = item.status != InstructionStatus::Canceled
        && item.status != InstructionStatus::Failed
        && !(item.kind == InstructionKind::Explore
            && item.status == InstructionStatus::Active
            && item.explore.is_none());
    let mut cancel = false;
    let frame = egui::Frame::new()
        .fill(BG_PANEL2)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .inner_margin(Margin::symmetric(12, 8))
        .corner_radius(CornerRadius::same(6));
    let response = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(truncate(&item.label, 34))
                        .color(TEXT)
                        .size(12.0),
                );
                right_aligned(ui, |ui| {
                    ui.label(
                        RichText::new(status_label(item.status))
                            .color(TEXT3)
                            .font(FontId::new(10.0, FontFamily::Monospace)),
                    );
                });
            });
            if show_bar {
                ui.add_space(4.0);
                let (bar_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 3.0), Sense::hover());
                ui.painter()
                    .rect_filled(bar_rect, CornerRadius::same(2), BORDER2);
                let progress = item.progress.clamp(0.0, 1.0);
                if progress > 0.0 {
                    ui.painter().rect_filled(
                        Rect::from_min_size(
                            bar_rect.min,
                            Vec2::new(bar_rect.width() * progress, bar_rect.height()),
                        ),
                        CornerRadius::same(2),
                        TEAL,
                    );
                }
            }
            if cancellable {
                ui.add_space(4.0);
                if flat_button(ui, "cancelar").clicked() {
                    cancel = true;
                }
            }
        })
        .response;
    let left_bar = Rect::from_min_max(
        response.rect.left_top(),
        Pos2::new(response.rect.left() + 3.0, response.rect.bottom()),
    );
    ui.painter()
        .rect_filled(left_bar, CornerRadius::same(1), border_color);
    if cancel {
        app.cancel_queue(&item.id);
    }
    ui.add_space(4.0);
}

fn status_label(status: InstructionStatus) -> &'static str {
    match status {
        InstructionStatus::Queued => "NA FILA",
        InstructionStatus::Active => "ATIVO",
        InstructionStatus::Paused => "PAUSADO",
        InstructionStatus::Done => "CONCLUÍDO",
        InstructionStatus::Failed => "FALHOU",
        InstructionStatus::Canceled => "CANCELADO",
    }
}

fn draw_storage_footer(app: &App, ui: &mut Ui) {
    if app.totals.is_empty() {
        ui.horizontal(|ui| {
            ui.label(muted("totais"));
            right_aligned(ui, |ui| {
                ui.label(mono("-").color(TEXT3));
            });
        });
        return;
    }
    ui.label(muted("totais"));
    for total in app.totals.iter().take(6) {
        ui.horizontal(|ui| {
            ui.label(mono(format!("#{}", total.item_id)).color(TEXT3));
            right_aligned(ui, |ui| {
                ui.label(mono(total.total.to_string()).color(TEXT2));
            });
        });
    }
}

/* ---------- Editor ---------- */

fn view_editor(app: &mut App, ui: &mut Ui) {
    egui::SidePanel::right("palette_panel")
        .exact_width(SIDE_W)
        .resizable(false)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(BG_PANEL))
        .show_inside(ui, |ui| palette_panel(app, ui));
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(BG_BASE))
        .show_inside(ui, |ui| {
            egui::TopBottomPanel::top("editor_toolbar_panel")
                .exact_height(44.0)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(BG_PANEL)
                        .inner_margin(Margin::symmetric(8, 6))
                        .stroke(Stroke::new(1.0_f32, BORDER)),
                )
                .show_inside(ui, |ui| editor_toolbar(app, ui));
            egui::TopBottomPanel::bottom("editor_status_panel")
                .exact_height(42.0)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(BG_PANEL)
                        .inner_margin(Margin::symmetric(12, 6))
                        .stroke(Stroke::new(1.0_f32, BORDER)),
                )
                .show_inside(ui, |ui| {
                    ui.add(
                        egui::Label::new(mono(app.editor_status.clone()).color(TEXT2)).wrap(),
                    );
                });
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG_BASE))
                .show_inside(ui, |ui| editor_canvas(app, ui));
        });
}

fn editor_toolbar(app: &mut App, ui: &mut Ui) {
    let current = app.viewer.as_ref().and_then(|v| v.edit_mode());
    let edit_count = app
        .viewer
        .as_ref()
        .map(|v| v.edit_stats().0)
        .unwrap_or(0);
    let mut next_mode: Option<Option<EditMode>> = None;
    let mut apply_clicked = false;
    let mut clear_edits = false;
    let mut clear_selection = false;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        for (mode, label) in [
            (EditMode::Select, "Selecionar"),
            (EditMode::Place, "Colocar"),
            (EditMode::Break, "Quebrar"),
        ] {
            let active = current == Some(mode);
            if tool_button(ui, label, active).clicked() {
                next_mode = Some(if active { None } else { Some(mode) });
            }
        }
        ui.add_space(8.0);
        let apply_button = egui::Button::new(
            RichText::new("Aplicar").color(if edit_count > 0 { AMBER } else { TEXT3 }).strong(),
        )
        .fill(if edit_count > 0 { AMBER_DIM } else { BG_PANEL2 })
        .stroke(Stroke::new(
            1.0_f32,
            if edit_count > 0 { AMBER } else { BORDER2 },
        ))
        .corner_radius(CornerRadius::same(6));
        if ui
            .add_enabled(edit_count > 0, apply_button)
            .on_hover_text("Difunde as edições contra o mundo real e enfileira Mine/Build")
            .clicked()
        {
            apply_clicked = true;
        }
        if flat_button(ui, "Limpar edições").clicked() {
            clear_edits = true;
        }
        if flat_button(ui, "Limpar seleção").clicked() {
            clear_selection = true;
        }
    });
    ui.add_space(4.0);
    rule(ui);

    if let Some(mode) = next_mode {
        if let Some(viewer) = app.viewer.as_mut() {
            viewer.set_edit_mode(mode);
        }
        if mode == Some(EditMode::Place)
            && app
                .viewer
                .as_ref()
                .and_then(|v| v.place_block())
                .is_none()
        {
            app.editor_status = "Escolha um bloco na paleta pra colocar.".to_string();
        } else {
            app.update_editor_status();
        }
    }
    if clear_edits {
        if let Some(viewer) = app.viewer.as_mut() {
            viewer.clear_edits();
        }
        app.update_editor_status();
    }
    if clear_selection {
        if let Some(viewer) = app.viewer.as_mut() {
            viewer.clear_selection();
        }
        app.update_editor_status();
    }
    if apply_clicked {
        app.apply_editor_edits();
    }
}

fn editor_canvas(app: &mut App, ui: &mut Ui) {
    let size = ui.available_size();
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, BG_BASE);

    let has_world = app.world.chunks_explored > 0;
    if !app.status.connected && !has_world {
        let centre = rect.center();
        painter.text(
            Pos2::new(centre.x, centre.y - 20.0),
            Align2::CENTER_CENTER,
            "Nada carregado ainda",
            FontId::new(16.0, FontFamily::Proportional),
            TEXT,
        );
        let detail = "O addon Java ainda não conectou e não há mundo em cache no disco. O editor usa o mundo real explorado para selecionar e comparar edições.";
        let galley = painter.layout(
            detail.to_string(),
            FontId::new(12.0, FontFamily::Proportional),
            TEXT3,
            (rect.width() - 60.0).min(420.0),
        );
        painter.galley(
            Pos2::new(centre.x - galley.size().x / 2.0, centre.y + 4.0),
            galley,
            TEXT3,
        );
        return;
    }
    if app.viewer.is_none() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Renderizador 3D indisponível (wgpu não inicializado)",
            FontId::new(15.0, FontFamily::Proportional),
            TEXT,
        );
        return;
    }

    let tool = app.viewer.as_ref().and_then(|v| v.edit_mode());
    let drag = response.drag_motion();
    let scroll = if response.hovered() {
        ui.input(|i| i.smooth_scroll_delta.y)
    } else {
        0.0
    };
    let (primary_down, middle_down, secondary_down) = ui.input(|i| {
        (
            i.pointer.button_down(egui::PointerButton::Primary),
            i.pointer.button_down(egui::PointerButton::Middle),
            i.pointer.button_down(egui::PointerButton::Secondary),
        )
    });
    let keyboard_allowed = !ui.ctx().wants_keyboard_input();
    let (axis_f, axis_r, axis_u, turbo, precise, focus_pressed, escape_pressed) =
        if keyboard_allowed {
            ui.input(|i| {
                let f = (i.key_down(egui::Key::W) || i.key_down(egui::Key::ArrowUp)) as i32
                    - (i.key_down(egui::Key::S) || i.key_down(egui::Key::ArrowDown)) as i32;
                let r = (i.key_down(egui::Key::D) || i.key_down(egui::Key::ArrowRight)) as i32
                    - (i.key_down(egui::Key::A) || i.key_down(egui::Key::ArrowLeft)) as i32;
                let u = (i.key_down(egui::Key::E) || i.key_down(egui::Key::Space)) as i32
                    - i.key_down(egui::Key::Q) as i32;
                (
                    f as f32,
                    r as f32,
                    u as f32,
                    i.modifiers.shift,
                    i.modifiers.alt,
                    i.key_pressed(egui::Key::F),
                    i.key_pressed(egui::Key::Escape),
                )
            })
        } else {
            (0.0, 0.0, 0.0, false, false, false, false)
        };
    let pointer_pos = response
        .interact_pointer_pos()
        .or_else(|| response.hover_pos());
    let latest_pointer = ui.input(|i| i.pointer.latest_pos());
    let mut status_dirty = false;
    let mut notice: Option<String> = None;

    {
        let viewer = app.viewer.as_mut().unwrap();
        if drag != egui::Vec2::ZERO {
            if middle_down {
                viewer.pan(drag.x, drag.y);
            } else if secondary_down {
                if tool.is_some() {
                    viewer.orbit(drag.x, drag.y);
                } else {
                    viewer.pan(drag.x, drag.y);
                }
            } else if primary_down && tool.is_none() {
                viewer.orbit(drag.x, drag.y);
            }
        }
        if scroll != 0.0 {
            viewer.zoom(scroll);
        }
        viewer.move_camera(app.frame_dt, axis_f, axis_r, axis_u, turbo, precise);
        if focus_pressed {
            viewer.focus_bot();
        }
        if escape_pressed {
            viewer.set_target_block(None);
            viewer.clear_selection();
            viewer.hover_at(None);
            status_dirty = true;
        }

        if tool == Some(EditMode::Select) {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = pointer_pos {
                    if viewer.selection_drag_start(pointer_ndc(rect, pos)) {
                        status_dirty = true;
                    }
                }
            }
            if response.dragged_by(egui::PointerButton::Primary) {
                if let Some(pos) = latest_pointer {
                    if viewer.selection_drag_update(pointer_ndc(rect, pos)) {
                        status_dirty = true;
                    }
                }
            }
            if response.drag_stopped() {
                viewer.selection_drag_end();
                status_dirty = true;
            }
        }

        let hover_ndc = if tool.is_some() {
            response.hover_pos().map(|pos| pointer_ndc(rect, pos))
        } else {
            None
        };
        viewer.hover_at(hover_ndc);

        if response.clicked_by(egui::PointerButton::Primary) {
            if let (Some(pos), Some(_)) = (pointer_pos, tool) {
                match viewer.editor_click(pointer_ndc(rect, pos)) {
                    crate::renderer::EditorClickResult::Changed => status_dirty = true,
                    crate::renderer::EditorClickResult::Notice(message) => {
                        notice = Some(message)
                    }
                    crate::renderer::EditorClickResult::Ignored => {}
                }
            }
        }
    }
    if let Some(message) = notice {
        app.editor_status = message;
    } else if status_dirty {
        app.update_editor_status();
    }

    let pixels_per_point = ui.ctx().pixels_per_point();
    let pixel_ratio_cap = app
        .viewer
        .as_ref()
        .map(|v| v.max_pixel_ratio())
        .unwrap_or(1.0);
    let scale = pixels_per_point.min(pixel_ratio_cap).max(0.5);
    let pixel_w = (rect.width() * scale).round().max(1.0) as u32;
    let pixel_h = (rect.height() * scale).round().max(1.0) as u32;
    let unfocused = !ui.input(|i| i.focused);
    let mesh_budget = app
        .viewer
        .as_ref()
        .map(|v| {
            if unfocused && v.unfocused_fps() > 0 {
                2.0
            } else {
                v.mesh_budget_ms()
            }
        })
        .unwrap_or(8.0);
    let texture = app
        .viewer
        .as_mut()
        .and_then(|v| v.frame(pixel_w, pixel_h, mesh_budget));
    if let Some(texture_id) = texture {
        painter.image(
            texture_id,
            rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let mob_labels = app
        .viewer
        .as_ref()
        .map(|viewer| viewer.mob_labels())
        .unwrap_or_default();
    draw_mob_labels(&painter, rect, &mob_labels);
}

fn palette_panel(app: &mut App, ui: &mut Ui) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.label(heading("Paleta"));
        right_aligned(ui, |ui| {
            let count = app.palette_blocks.len();
            ui.label(mono(count.to_string()).color(TEXT3));
        });
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let resp = text_input(ui, &mut app.palette_query, "buscar bloco…", ui.available_width() - 8.0);
        let _ = resp;
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.add_space(8.0);
        let present: std::collections::HashSet<&'static str> = app
            .palette_blocks
            .iter()
            .map(|b| palette::palette_category_of(b))
            .collect();
        for category in palette::PALETTE_CATEGORIES {
            if category.id != "all" && !present.contains(category.id) {
                continue;
            }
            let active = app.palette_category == category.id;
            let text_color = if active { AMBER } else { TEXT3 };
            let fill = if active { AMBER_DIM } else { Color32::TRANSPARENT };
            let stroke = if active {
                Stroke::new(1.0_f32, AMBER)
            } else {
                Stroke::new(1.0_f32, BORDER)
            };
            let btn = ui.add(
                egui::Button::new(RichText::new(category.label).color(text_color).size(11.0))
                    .fill(fill)
                    .stroke(stroke)
                    .corner_radius(CornerRadius::same(4)),
            );
            if btn.clicked() {
                app.palette_category = category.id.to_string();
            }
        }
    });
    ui.add_space(6.0);
    rule(ui);

    if app.palette_blocks.is_empty() {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Paleta vazia").color(TEXT).size(13.0).strong());
            ui.add_space(4.0);
            let detail = if let Some(err) = &app.atlas_failed {
                format!("Não consegui ler o atlas do client jar local: {err}")
            } else if app.atlas_loading {
                "Lendo as texturas reais do client jar local…".to_string()
            } else {
                "A paleta é montada com as texturas reais do atlas, que só existe depois da primeira conexão do addon (é de lá que vem a versão do Minecraft).".to_string()
            };
            ui.add(
                egui::Label::new(RichText::new(detail).color(TEXT3).size(12.0)).wrap(),
            );
        });
        return;
    }

    let query = app.palette_query.trim().to_lowercase();
    let blocks: Vec<String> = app
        .palette_blocks
        .iter()
        .filter(|block| {
            app.palette_category == "all"
                || palette::palette_category_of(block) == app.palette_category
        })
        .filter(|block| query.is_empty() || block.to_lowercase().contains(&query))
        .cloned()
        .collect();
    let shown: Vec<String> = blocks.iter().take(PALETTE_LIMIT).cloned().collect();
    let ctx = ui.ctx().clone();

    // Lazily build the 32×32 icon texture for visible palette entries.
    let new_icons: Vec<(String, image::RgbaImage)> = shown
        .iter()
        .filter(|block| !app.palette_icons.contains_key(*block))
        .filter_map(|block| {
            let atlas = app.atlas.as_ref()?;
            let (rect, known) = palette::face_rect(&atlas.textures, block, BlockFace::Top)?;
            if !known {
                return None;
            }
            let width = atlas.rgba.width() as f32;
            let height = atlas.rgba.height() as f32;
            let x0 = (rect.u0 * width).floor() as u32;
            let y0 = (rect.v0 * height).floor() as u32;
            let x1 = (rect.u1 * width).ceil() as u32;
            let y1 = (rect.v1 * height).ceil() as u32;
            let sw = x1.saturating_sub(x0).max(1);
            let sh = y1.saturating_sub(y0).max(1);
            let mut img = image::RgbaImage::new(32, 32);
            for y in 0..32u32 {
                let sy = (y0 + (y * sh / 32)).min(atlas.rgba.height() - 1);
                for x in 0..32u32 {
                    let sx = (x0 + (x * sw / 32)).min(atlas.rgba.width() - 1);
                    img.put_pixel(x, y, *atlas.rgba.get_pixel(sx, sy));
                }
            }
            Some((block.clone(), img))
        })
        .collect();
    for (block, img) in new_icons {
        let handle = ctx.load_texture(
            format!("palette_icon_{block}"),
            palette::color_image_from_rgba(&img),
            egui::TextureOptions::NEAREST,
        );
        app.palette_icons.insert(block, Some(handle));
    }
    for block in &shown {
        app.palette_icons.entry(block.clone()).or_insert(None);
    }
    let count = blocks.len();
    let mut clicked_block: Option<String> = None;
    ui.add_space(4.0);
    ScrollArea::vertical()
        .id_salt("palette_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(4.0);
                for block in &shown {
                    let selected = app
                        .viewer
                        .as_ref()
                        .and_then(|viewer| viewer.place_block())
                        .map(|current| current == block.as_str())
                        .unwrap_or(false);
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(94.0, 70.0), Sense::click());
                    let icon_pos = Pos2::new(rect.center().x, rect.top() + 24.0);
                    let border = if selected {
                        AMBER
                    } else if response.hovered() {
                        BORDER2
                    } else {
                        BORDER
                    };
                    let fill = if selected {
                        AMBER_DIM
                    } else if response.hovered() {
                        BG_PANEL2
                    } else {
                        BG_PANEL
                    };
                    ui.painter().rect(
                        rect,
                        CornerRadius::same(6),
                        fill,
                        Stroke::new(1.0_f32, border),
                        StrokeKind::Inside,
                    );
                    if let Some(Some(tex)) = app.palette_icons.get(block) {
                        ui.painter().image(
                            tex.id(),
                            Rect::from_center_size(icon_pos, Vec2::new(32.0, 32.0)),
                            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    let label = block.replace('_', " ");
                    ui.painter().text(
                        Pos2::new(rect.center().x, rect.bottom() - 8.0),
                        Align2::CENTER_BOTTOM,
                        truncate(&label, 13),
                        FontId::new(9.0, FontFamily::Proportional),
                        if selected { AMBER } else { TEXT2 },
                    );
                    if response.clicked() {
                        clicked_block = Some(block.clone());
                    }
                }
            });
            if count > shown.len() {
                ui.add_space(4.0);
                ui.vertical_centered(|ui| {
                    ui.label(muted(format!("+{} blocos — refine a busca", count - shown.len())));
                });
            }
            ui.add_space(8.0);
        });
    if let Some(block) = clicked_block {
        if let Some(viewer) = app.viewer.as_mut() {
            viewer.set_place_block(Some(block));
            viewer.set_edit_mode(Some(EditMode::Place));
        }
        app.update_editor_status();
    }
}

/* ---------- Armazém ---------- */

fn view_armazem(app: &mut App, ui: &mut Ui) {
    egui::Frame::new()
        .fill(BG_BASE)
        .inner_margin(Margin::symmetric(24, 18))
        .show(ui, |ui| {
            ui.label(heading("Armazém — totais agregados por item"));
            ui.add_space(10.0);
            if app.totals.is_empty() {
                card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.add_space(18.0);
                        ui.label(RichText::new("Nenhum baú indexado").color(TEXT).size(13.0).strong());
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Baús aparecem aqui assim que o addon Java reporta posição e conteúdo pelo socket local — ver docs/SPEC.md, seção \"Índice de armazenamento\".",
                                )
                                .color(TEXT3)
                                .size(12.0),
                            )
                            .wrap(),
                        );
                        ui.add_space(18.0);
                    });
                });
            } else {
                egui::Grid::new("storage_totals_grid")
                    .num_columns(3)
                    .spacing([24.0, 6.0])
                    .striped(true)
                    .show(ui, |ui| {
                        ui.label(mono("item").color(TEXT3));
                        ui.label(mono("baús").color(TEXT3));
                        ui.label(mono("quantidade").color(TEXT3));
                        ui.end_row();
                        for total in &app.totals {
                            ui.label(mono(format!("#{}", total.item_id)).color(TEXT2));
                            ui.label(mono(total.chest_count.to_string()).color(TEXT2));
                            ui.label(mono(total.total.to_string()).color(TEXT));
                            ui.end_row();
                        }
                    });
            }
        });
}

/* ---------- Config ---------- */

fn decimal(value: f32) -> String {
    let s = if (value.fract()).abs() < f32::EPSILON {
        format!("{value:.0}")
    } else {
        format!("{value}")
    };
    s.replace('.', ",")
}

fn config_value_label(key: &str, settings: &baritone_orchestrator_core::settings::Settings) -> String {
    match key {
        "fog_far" => format!("{} blocos", decimal(settings.fog_far)),
        "mesh_budget_ms" => format!("{} ms", decimal(settings.mesh_budget_ms)),
        "max_pixel_ratio" => format!("{}×", decimal(settings.max_pixel_ratio)),
        "fps_cap" => {
            if settings.fps_cap == 0 {
                "sem limite".to_string()
            } else {
                format!("{} fps", settings.fps_cap)
            }
        }
        "unfocused_fps" => {
            if settings.unfocused_fps == 0 {
                "sem economia".to_string()
            } else {
                format!("{} fps", settings.unfocused_fps)
            }
        }
        "state_interval_ms" => format!("{} ms", settings.state_interval_ms),
        "pose_interval_ms" => format!("{} ms", settings.pose_interval_ms),
        "chunks_per_refresh" => format!("{} chunks", settings.chunks_per_refresh),
        "curseforge_root" => {
            if settings.curseforge_root.trim().is_empty() {
                "detectar sozinho".to_string()
            } else {
                settings.curseforge_root.clone()
            }
        }
        "offline_username" => settings.offline_username.clone(),
        "java_memory_mb" => format!("{} MB", settings.java_memory_mb),
        _ => "-".to_string(),
    }
}

fn config_row(
    ui: &mut Ui,
    label: &str,
    detail: &str,
    value: String,
    add_control: impl FnOnce(&mut Ui) -> bool,
) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let info_w = 520.0_f32.min(ui.available_width() * 0.58);
        ui.allocate_ui_with_layout(Vec2::new(info_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.label(RichText::new(label).color(TEXT).size(13.0));
            ui.add(egui::Label::new(RichText::new(detail).color(TEXT3).size(11.5)).wrap());
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            let changed = add_control(ui);
            ui.label(mono(value).color(TEXT2));
            if changed {
                // The caller reads this via the temp flag in `view_config`.
                ui.data_mut(|d| d.insert_temp(egui::Id::new("config_changed"), true));
            }
        });
    });
}

fn view_config(app: &mut App, ui: &mut Ui) {
    let loaded = app.settings.is_some();
    let status_color = if app.config_status_error { DANGER } else { TEXT3 };
    ScrollArea::vertical()
        .id_salt("config_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(BG_BASE)
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(heading("Configurações"));
                        right_aligned(ui, |ui| {
                            ui.label(mono(app.config_status.clone()).color(status_color));
                        });
                    });
                    ui.add_space(8.0);

                    ui.data_mut(|d| d.insert_temp(egui::Id::new("config_changed"), false));

                    config_section(ui, "Viewer 3D", |ui| {
                        let Some(s) = app.settings.as_mut() else {
                            config_placeholder(ui, "fog_far");
                            return;
                        };
                        let current = s.fog_far;
                        let value = config_value_label("fog_far", s);
                        config_row(
                            ui,
                            "Distância do horizonte",
                            "Onde o fog fecha o mundo. Menor esconde o terreno distante e alivia a GPU; maior mostra mais longe (até o limite do que o viewer mantém montado).",
                            value,
                            |ui| {
                                let resp = ui.add(
                                    egui::Slider::new(&mut s.fog_far, 100.0..=400.0)
                                        .show_value(false)
                                        .step_by(20.0),
                                );
                                resp.changed()
                            },
                        );
                        let _ = current;
                        let value = config_value_label("mesh_budget_ms", s);
                        config_row(
                            ui,
                            "Montagem de chunks por frame",
                            "Teto de tempo por frame pra montar as malhas dos chunks que chegam. Mais alto preenche mais rápido; mais baixo evita engasgo em mundo grande.",
                            value,
                            |ui| {
                                ui.add(
                                    egui::Slider::new(&mut s.mesh_budget_ms, 2.0..=20.0)
                                        .show_value(false)
                                        .step_by(1.0),
                                )
                                .changed()
                            },
                        );
                        let value = config_value_label("max_pixel_ratio", s);
                        config_row(
                            ui,
                            "Resolução máxima",
                            "Teto do pixel ratio do canvas 3D. 1× alivia bastante em tela HiDPI; 2× é a nitidez máxima.",
                            value,
                            |ui| select_f32(ui, &mut s.max_pixel_ratio, &[(1.0, "1×"), (1.5, "1,5×"), (2.0, "2×")]),
                        );
                        let value = config_value_label("fps_cap", s);
                        config_row(
                            ui,
                            "Teto de FPS",
                            "Limite de quadros do viewer. Sem limite deixa o sistema decidir (vsync).",
                            value,
                            |ui| {
                                select_u32(
                                    ui,
                                    &mut s.fps_cap,
                                    &[
                                        (0, "sem limite"),
                                        (30, "30 fps"),
                                        (60, "60 fps"),
                                        (90, "90 fps"),
                                        (120, "120 fps"),
                                    ],
                                )
                            },
                        );
                        let value = config_value_label("unfocused_fps", s);
                        config_row(
                            ui,
                            "FPS com a janela sem foco",
                            "Ritmo do viewer quando o app está atrás de outra janela (ex: o jogo). Nesse estado ele também usa um orçamento de malha menor — \"sem economia\" volta ao ritmo normal.",
                            value,
                            |ui| {
                                select_u32(
                                    ui,
                                    &mut s.unfocused_fps,
                                    &[
                                        (0, "sem economia"),
                                        (3, "3 fps"),
                                        (5, "5 fps"),
                                        (10, "10 fps"),
                                        (15, "15 fps"),
                                        (30, "30 fps"),
                                    ],
                                )
                            },
                        );
                    });

                    config_section(ui, "Comportamento do app", |ui| {
                        let Some(s) = app.settings.as_mut() else {
                            config_placeholder(ui, "state_interval_ms");
                            return;
                        };
                        let value = config_value_label("state_interval_ms", s);
                        config_row(
                            ui,
                            "Atualização de estado",
                            "Frequência com que o app lê fila, vitais e mundo do backend. O addon manda vitais 1×/s — abaixo disso não chega dado novo.",
                            value,
                            |ui| {
                                ui.add(
                                    egui::Slider::new(&mut s.state_interval_ms, 250..=5000)
                                        .show_value(false)
                                        .step_by(250.0),
                                )
                                .changed()
                            },
                        );
                        let value = config_value_label("pose_interval_ms", s);
                        config_row(
                            ui,
                            "Atualização da pose",
                            "Cadência da pose do jogador no viewer. O addon manda posição 4×/s (250 ms) — abaixo disso a interpolação repete posições.",
                            value,
                            |ui| {
                                ui.add(
                                    egui::Slider::new(&mut s.pose_interval_ms, 100..=1000)
                                        .show_value(false)
                                        .step_by(50.0),
                                )
                                .changed()
                            },
                        );
                        let value = config_value_label("chunks_per_refresh", s);
                        config_row(
                            ui,
                            "Chunks por atualização",
                            "Quantos chunks em cache o viewer pede por atualização de estado; cada um vira uma resposta do backend.",
                            value,
                            |ui| {
                                ui.add(
                                    egui::Slider::new(&mut s.chunks_per_refresh, 1..=64)
                                        .show_value(false)
                                        .step_by(1.0),
                                )
                                .changed()
                            },
                        );
                    });

                    config_section(ui, "Minecraft (aba Jogar)", |ui| {
                        let Some(s) = app.settings.as_mut() else {
                            config_placeholder(ui, "curseforge_root");
                            return;
                        };
                        let value = config_value_label("curseforge_root", s);
                        config_row(
                            ui,
                            "Pasta do CurseForge",
                            "A pasta que contém Install/ e Instances/ (padrão: ~/Documents/curseforge/minecraft). Vazio detecta sozinho.",
                            value,
                            |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut s.curseforge_root)
                                        .hint_text("detectar sozinho")
                                        .desired_width(240.0)
                                        .font(FontId::new(12.0, FontFamily::Monospace)),
                                )
                                .changed()
                            },
                        );
                        let value = config_value_label("offline_username", s);
                        config_row(
                            ui,
                            "Nick na sessão offline",
                            "Nome mostrado no jogo quando ele é aberto pela aba Jogar (sem login) — singleplayer não valida credencial.",
                            value,
                            |ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut s.offline_username)
                                        .desired_width(240.0)
                                        .font(FontId::new(12.0, FontFamily::Monospace)),
                                );
                                if resp.changed() && s.offline_username.chars().count() > 32 {
                                    s.offline_username = s.offline_username.chars().take(32).collect();
                                }
                                resp.changed()
                            },
                        );
                        let value = config_value_label("java_memory_mb", s);
                        config_row(
                            ui,
                            "Memória do jogo",
                            "Quanto de RAM o Minecraft aberto pela aba Jogar pode usar (-Xmx).",
                            value,
                            |ui| {
                                ui.add(
                                    egui::Slider::new(&mut s.java_memory_mb, 1024..=32768)
                                        .show_value(false)
                                        .step_by(1024.0),
                                )
                                .changed()
                            },
                        );
                    });

                    ui.add_space(12.0);
                    let changed = ui.data(|d| d.get_temp::<bool>(egui::Id::new("config_changed")).unwrap_or(false));
                    if changed {
                        app.schedule_settings_save();
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(loaded, egui::Button::new("Restaurar padrões").fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0_f32, BORDER))).clicked() {
                            app.reset_settings();
                        }
                        if flat_button(ui, "Recarregar").clicked() {
                            app.reload_settings();
                        }
                        ui.label(muted("Salvas em disco — valem pra próxima sessão."));
                    });
                    ui.add_space(18.0);
                });
        });
}

fn config_section(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).color(TEXT2).size(14.0).strong());
    ui.add_space(2.0);
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
        ui.add_space(4.0);
    });
}

fn config_placeholder(ui: &mut Ui, key: &str) {
    ui.label(muted("-"));
    let _ = key;
}

fn select_f32(ui: &mut Ui, value: &mut f32, options: &[(f32, &str)]) -> bool {
    let current_label = options
        .iter()
        .find(|(v, _)| (*v - *value).abs() < 0.001)
        .map(|(_, label)| *label)
        .unwrap_or("-");
    let mut changed = false;
    egui::ComboBox::from_id_salt(format!("select_f32_{}", current_label))
        .selected_text(current_label)
        .width(130.0)
        .show_ui(ui, |ui| {
            for (v, label) in options {
                if ui.selectable_value(value, *v, *label).changed() {
                    changed = true;
                }
            }
        });
    changed
}

fn select_u32(ui: &mut Ui, value: &mut u32, options: &[(u32, &str)]) -> bool {
    let current_label = options
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, label)| *label)
        .unwrap_or("-");
    let mut changed = false;
    egui::ComboBox::from_id_salt(format!("select_u32_{}_{}", current_label, *value))
        .selected_text(current_label)
        .width(130.0)
        .show_ui(ui, |ui| {
            for (v, label) in options {
                if ui.selectable_value(value, *v, *label).changed() {
                    changed = true;
                }
            }
        });
    changed
}

/* ---------- Jogar ---------- */

fn view_jogar(app: &mut App, ui: &mut Ui) {
    let status_color = if app.launch.status_error { DANGER } else { TEXT3 };
    ScrollArea::vertical()
        .id_salt("launch_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .fill(BG_BASE)
                .inner_margin(Margin::symmetric(24, 18))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(heading("Jogar"));
                        right_aligned(ui, |ui| {
                            ui.label(mono(app.launch.status.clone()).color(status_color));
                        });
                    });
                    ui.add_space(8.0);
                    launch_installation(app, ui);
                    launch_instances(app, ui);
                    launch_worlds(app, ui);
                    ui.add_space(18.0);
                });
        });
}

fn launch_installation(app: &mut App, ui: &mut Ui) {
    config_section(ui, "Instalação", |ui| {
        match &app.launch.setup {
            None => {
                ui.label(muted("carregando…"));
            }
            Some(setup) => {
                if let Some(root) = &setup.root {
                    ui.label(secondary(format!("CurseForge: {root}")));
                    let java = match (&setup.java, &setup.java_version) {
                        (Some(java), Some(version)) => format!("{java} ({version})"),
                        (Some(java), None) => java.clone(),
                        _ => "não encontrado".to_string(),
                    };
                    ui.label(secondary(format!("Java: {java}")));
                } else {
                    ui.label(
                        RichText::new(
                            setup
                                .problem
                                .clone()
                                .unwrap_or_else(|| "instalação não encontrada".to_string()),
                        )
                        .color(DANGER)
                        .size(12.0),
                    );
                }
                if setup.root.is_some() {
                    if let Some(problem) = &setup.problem {
                        ui.label(RichText::new(problem.clone()).color(DANGER).size(12.0));
                    }
                }
            }
        }
        ui.add_space(6.0);
        let ready = app.launch_ready();
        let mut launch = false;
        let mut preview = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(ready, egui::Button::new(RichText::new("Abrir Minecraft").color(TEXT)))
                .clicked()
            {
                launch = true;
            }
            if ui
                .add_enabled(ready, egui::Button::new("Prévia do comando").fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0_f32, BORDER)))
                .clicked()
            {
                preview = true;
            }
            let state = if app.game_status.running {
                format!("jogando (pid {})", app.game_status.pid.unwrap_or(0))
            } else if let Some(code) = app.game_status.exit_code {
                format!("encerrado (código {code})")
            } else {
                "parado".to_string()
            };
            let color = if app.game_status.running { SUCCESS } else { TEXT3 };
            ui.label(mono(state).color(color));
        });
        ui.label(muted(
            "Abre a instância direto pelo Java do CurseForge, em sessão offline: singleplayer entra (inclusive direto num mundo); servidor com online-mode não.",
        ));
        if let Some(preview) = &app.launch.preview {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(BG_BASE)
                .stroke(Stroke::new(1.0_f32, BORDER))
                .inner_margin(Margin::same(8))
                .corner_radius(CornerRadius::same(6))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "{}\n\n# log: {}",
                                preview.command, preview.log_path
                            ))
                            .font(FontId::new(11.0, FontFamily::Monospace))
                            .color(TEXT2),
                        )
                        .wrap(),
                    );
                });
        }
        if launch {
            app.launch_game(None);
        }
        if preview {
            app.preview_launch();
        }
    });
}

fn launch_instances(app: &mut App, ui: &mut Ui) {
    let mut selected: Option<String> = None;
    config_section(ui, "Instâncias", |ui| {
        if app.launch.instances.is_empty() {
            let hint = if app.launch.setup.as_ref().and_then(|s| s.root.as_ref()).is_none() {
                "Nenhuma instância encontrada — aponte a pasta do CurseForge na aba Config."
            } else {
                "Nenhuma instância encontrada."
            };
            ui.label(muted(hint));
            return;
        }
        for instance in &app.launch.instances {
            let active = app.launch.instance_id.as_deref() == Some(instance.id.as_str());
            let fill = if active { TEAL_DIM } else { BG_PANEL };
            let stroke = if active {
                Stroke::new(1.0_f32, TEAL)
            } else {
                Stroke::new(1.0_f32, BORDER)
            };
            let resp = egui::Frame::new()
                .fill(fill)
                .stroke(stroke)
                .inner_margin(Margin::symmetric(10, 6))
                .corner_radius(CornerRadius::same(6))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&instance.name).color(if active { TEAL } else { TEXT }).size(13.0));
                        right_aligned(ui, |ui| {
                            ui.label(mono(format!(
                                "{} · {}",
                                instance.game_version,
                                if instance.modloader.is_empty() { "vanilla" } else { &instance.modloader }
                            )).color(TEXT3));
                        });
                    });
                })
                .response
                .interact(Sense::click());
            if resp.clicked() {
                selected = Some(instance.id.clone());
            }
            ui.add_space(4.0);
        }
    });
    if let Some(id) = selected {
        app.launch.instance_id = Some(id);
        app.refresh_launch_worlds();
    }
}

fn launch_worlds(app: &mut App, ui: &mut Ui) {
    let mut launch_world: Option<String> = None;
    let worlds_snapshot: Vec<(String, String, u64)> = app
        .launch
        .worlds
        .iter()
        .map(|w| (w.id.clone(), w.name.clone(), w.last_modified_ms))
        .collect();
    let has_instance = app.launch.instance_id.is_some();
    let dates: Vec<String> = worlds_snapshot
        .iter()
        .map(|(_, _, ms)| app.format_world_date(*ms))
        .collect();
    config_section(ui, "Mundos", |ui| {
        if !has_instance {
            return;
        }
        if worlds_snapshot.is_empty() {
            ui.label(RichText::new("Nenhum mundo nesta instância").color(TEXT).size(13.0).strong());
            ui.label(muted(
                "Crie um mundo pelo jogo (dá pra abrir o Minecraft sem mundo e criar lá) — ele aparece aqui pra abrir direto.",
            ));
            return;
        }
        for (i, (id, name, _ms)) in worlds_snapshot.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(name).color(TEXT).size(13.0));
                    ui.label(muted(format!("Última alteração: {}", dates[i])));
                });
                right_aligned(ui, |ui| {
                    if flat_button(ui, "Abrir neste mundo").clicked() {
                        launch_world = Some(id.clone());
                    }
                });
            });
            ui.add_space(4.0);
        }
    });
    if let Some(id) = launch_world {
        app.launch_game(Some(id));
    }
}
