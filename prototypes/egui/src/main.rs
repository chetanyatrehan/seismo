//! Prototype B: egui, an immediate-mode UI library, through its eframe app shell.
//!
//! Immediate mode: the whole UI is described again in code on every frame, and egui
//! redraws when something changes. It is fast to write; the question is the cost of the
//! GPU renderer at startup and in memory.

#![windows_subsystem = "windows"]

use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, FontData, FontDefinitions, FontFamily, FontId, Layout, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, Vec2,
};
use proto_common::{HISTORY, Sampler, format_mb, palette};

fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

struct ProtoApp {
    sampler: Sampler,
    last_sample: Instant,
    first_frame: bool,
}

/// Loads the Windows fonts the mockup uses, instead of fonts bundled in the exe.
fn windows_fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::empty();
    let dir = std::path::Path::new(r"C:\Windows\Fonts");
    for (key, file, family) in [
        ("segoe", "SegUIVar.ttf", FontFamily::Proportional),
        ("consolas", "consola.ttf", FontFamily::Monospace),
    ] {
        if let Ok(bytes) = std::fs::read(dir.join(file)) {
            fonts
                .font_data
                .insert(key.into(), Arc::new(FontData::from_owned(bytes)));
            fonts.families.entry(family).or_default().push(key.into());
        }
    }
    fonts
}

impl eframe::App for ProtoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.last_sample.elapsed() >= Duration::from_secs(1) {
            self.sampler.sample();
            self.last_sample = Instant::now();
        }
        // Wake up once a second for the next sample; nothing redraws in between.
        ui.ctx().request_repaint_after(Duration::from_secs(1));

        let s = &self.sampler;
        let mono = |size| FontId::monospace(size);
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, rgb(palette::PAPER));

        egui::Frame::NONE.inner_margin(20.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Live")
                        .size(20.0)
                        .color(rgb(palette::INK))
                        .strong(),
                );
                ui.label(
                    RichText::new(format!("every 1 s · {} processes", s.process_count))
                        .font(mono(12.5))
                        .color(rgb(palette::INK_2)),
                );
            });
            ui.add_space(8.0);

            // CPU strip.
            let (strip, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(strip, 0.0, rgb(palette::SHEET));
            p.rect_stroke(
                strip,
                0.0,
                Stroke::new(1.0, rgb(palette::RULE_STRONG)),
                StrokeKind::Inside,
            );
            p.text(
                strip.min + Vec2::new(12.0, 10.0),
                egui::Align2::LEFT_TOP,
                "CPU",
                FontId::proportional(11.0),
                rgb(palette::INK_2),
            );
            p.text(
                strip.min + Vec2::new(12.0, 30.0),
                egui::Align2::LEFT_TOP,
                format!("{:.0} %", s.total_cpu),
                mono(22.0),
                rgb(palette::INK),
            );
            let g = Rect::from_min_max(
                strip.min + Vec2::new(170.0, 12.0),
                strip.max - Vec2::new(12.0, 12.0),
            );
            for i in 0..=24 {
                let x = g.left() + g.width() * i as f32 / 24.0;
                let c = if i % 6 == 0 {
                    palette::RULE
                } else {
                    palette::RULE_FINE
                };
                p.line_segment(
                    [Pos2::new(x, g.top()), Pos2::new(x, g.bottom())],
                    Stroke::new(1.0, rgb(c)),
                );
            }
            for i in 0..=4 {
                let y = g.top() + g.height() * i as f32 / 4.0;
                let c = if i % 2 == 0 {
                    palette::RULE
                } else {
                    palette::RULE_FINE
                };
                p.line_segment(
                    [Pos2::new(g.left(), y), Pos2::new(g.right(), y)],
                    Stroke::new(1.0, rgb(c)),
                );
            }
            let pts: Vec<Pos2> = s
                .cpu_history
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    Pos2::new(
                        g.left() + g.width() * i as f32 / (HISTORY - 1) as f32,
                        g.bottom() - v.clamp(0.0, 100.0) / 100.0 * g.height(),
                    )
                })
                .collect();
            p.add(egui::Shape::line(
                pts.clone(),
                Stroke::new(1.25, rgb(palette::INK)),
            ));
            if let Some(last) = pts.last() {
                p.circle_filled(*last - Vec2::new(1.5, 0.0), 2.5, rgb(palette::RED));
            }
            ui.add_space(14.0);

            // Table of apps, built from real egui labels so the screen reader sees them.
            let rows = ((ui.available_height() - 50.0) / 28.0).max(0.0) as usize;
            egui::Frame::NONE
                .fill(rgb(palette::SHEET))
                .stroke(Stroke::new(1.0, rgb(palette::RULE_STRONG)))
                .inner_margin(egui::Margin::symmetric(12, 0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing = Vec2::new(16.0, 0.0);
                    let widths = [80.0, 100.0, 120.0];
                    let name_w = ui.available_width() - widths.iter().sum::<f32>() - 3.0 * 16.0;
                    let cell = |ui: &mut egui::Ui, w: f32, right: bool, text: RichText| {
                        let layout = if right {
                            Layout::right_to_left(Align::Center)
                        } else {
                            Layout::left_to_right(Align::Center)
                        };
                        ui.allocate_ui_with_layout(Vec2::new(w, 28.0), layout, |ui| {
                            ui.set_min_size(Vec2::new(w, 28.0));
                            ui.add(egui::Label::new(text).truncate());
                        });
                    };
                    let head = |t: &str| {
                        RichText::new(t)
                            .size(11.0)
                            .strong()
                            .color(rgb(palette::INK_2))
                    };
                    ui.horizontal(|ui| {
                        cell(ui, name_w, false, head("NAME"));
                        for (h, w) in ["PROCS", "CPU", "MEMORY"].into_iter().zip(widths) {
                            cell(ui, w, true, head(h));
                        }
                    });
                    for app in s.apps.iter().take(rows) {
                        let r = ui.cursor().min.y;
                        ui.painter().hline(
                            ui.max_rect().x_range(),
                            r,
                            Stroke::new(1.0, rgb(palette::RULE_FINE)),
                        );
                        ui.horizontal(|ui| {
                            cell(
                                ui,
                                name_w,
                                false,
                                RichText::new(&app.name).size(13.0).color(rgb(palette::INK)),
                            );
                            let num =
                                |t: String, c: u32| RichText::new(t).font(mono(12.5)).color(rgb(c));
                            cell(
                                ui,
                                widths[0],
                                true,
                                num(app.processes.to_string(), palette::INK),
                            );
                            cell(
                                ui,
                                widths[1],
                                true,
                                num(
                                    format!("{:.1}%", app.cpu),
                                    if app.cpu >= 25.0 {
                                        palette::RED
                                    } else {
                                        palette::INK
                                    },
                                ),
                            );
                            cell(
                                ui,
                                widths[2],
                                true,
                                num(format_mb(app.memory_mb), palette::INK),
                            );
                        });
                    }
                });
        });

        if self.first_frame {
            self.first_frame = false;
            proto_common::report_first_frame();
        }
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Seismo prototype: egui")
            .with_inner_size([960.0, 680.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Seismo prototype: egui",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_fonts(windows_fonts());
            cc.egui_ctx.set_theme(egui::Theme::Light);
            Ok(Box::new(ProtoApp {
                sampler: Sampler::new(),
                last_sample: Instant::now(),
                first_frame: true,
            }))
        }),
    )
}
