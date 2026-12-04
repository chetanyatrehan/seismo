//! Prototype A: Slint, a declarative UI toolkit with its own markup language.
//!
//! The UI is described in `.slint` markup (here inline, with the `slint!` macro) and
//! compiled to Rust at build time. Rust code only feeds data in. This build uses Slint's
//! software renderer: it draws on the CPU, so no GPU driver is loaded.

#![windows_subsystem = "windows"]

use std::rc::Rc;
use std::time::Duration;

use proto_common::{HISTORY, Sampler, format_mb};
use slint::{ModelRc, SharedString, Timer, TimerMode, VecModel};

slint::slint! {
    #[edition = "1.19"]
    export struct AppRow { name: string, procs: string, cpu: string, memory: string, hot: bool }

    component Num inherits Text {
        font-family: "Consolas";
        font-size: 12.5px;
        horizontal-alignment: right;
        vertical-alignment: center;
    }

    component Label inherits Text {
        font-size: 11px;
        font-weight: 600;
        color: #57544c;
        vertical-alignment: center;
    }

    export component MainWindow inherits Window {
        title: "Seismo prototype: Slint";
        preferred-width: 960px;
        preferred-height: 680px;
        background: #e9e6df;
        default-font-family: "Segoe UI Variable Text";
        default-font-size: 13px;

        in property <int> process-count;
        in property <string> cpu-now;
        in property <string> trace;
        in property <length> pen-y;
        in property <[AppRow]> rows;

        VerticalLayout {
            padding: 20px;
            spacing: 12px;

            HorizontalLayout {
                spacing: 14px;
                alignment: start;
                Text { text: "Live"; font-size: 20px; font-weight: 600; color: #24231f; font-family: "Segoe UI Variable Display"; }
                Text { text: "every 1 s · " + root.process-count + " processes"; font-family: "Consolas"; font-size: 12.5px; color: #57544c; vertical-alignment: center; }
            }

            // CPU strip: number on the left, trace on ruled paper on the right.
            Rectangle {
                height: 110px;
                background: #f1efe9;
                border-width: 1px;
                border-color: #b3ac9f;

                Label { x: 12px; y: 8px; text: "CPU"; }
                Text { x: 12px; y: 30px; text: root.cpu-now; font-family: "Consolas"; font-size: 22px; color: #24231f; }

                graph := Rectangle {
                    x: 170px;
                    y: 12px;
                    width: parent.width - 182px;
                    height: parent.height - 24px;
                    for i in 25: Rectangle { x: graph.width * i / 24 - 0.5px; width: 1px; background: Math.mod(i, 6) == 0 ? #d0cbc1 : #dedad2; }
                    for i in 5: Rectangle { y: graph.height * i / 4 - 0.5px; height: 1px; background: Math.mod(i, 2) == 0 ? #d0cbc1 : #dedad2; }
                    Path {
                        width: 100%;
                        height: 100%;
                        viewbox-width: 590;
                        viewbox-height: 100;
                        fit: fill;
                        commands: root.trace;
                        stroke: #24231f;
                        stroke-width: 1.25px;
                    }
                    Rectangle { x: graph.width - 4px; y: root.pen-y * graph.height / 100px - 2.5px; width: 5px; height: 5px; border-radius: 2.5px; background: #b0172d; }
                }
            }

            // Table of apps.
            Rectangle {
                background: #f1efe9;
                border-width: 1px;
                border-color: #b3ac9f;
                clip: true;

                VerticalLayout {
                    padding-left: 12px;
                    padding-right: 12px;
                    alignment: start;
                    HorizontalLayout {
                        height: 30px;
                        spacing: 16px;
                        Label { text: "NAME"; horizontal-stretch: 1; }
                        Label { text: "PROCS"; width: 80px; horizontal-alignment: right; }
                        Label { text: "CPU"; width: 100px; horizontal-alignment: right; }
                        Label { text: "MEMORY"; width: 120px; horizontal-alignment: right; }
                    }
                    Rectangle { height: 1px; background: #b3ac9f; }
                    // A scroll area, so the list does not make the window taller.
                    Flickable {
                        vertical-stretch: 1;
                        VerticalLayout {
                        alignment: start;
                        for row in root.rows: VerticalLayout {
                        HorizontalLayout {
                            height: 27px;
                            spacing: 16px;
                            Text { text: row.name; color: #24231f; vertical-alignment: center; horizontal-stretch: 1; overflow: elide; }
                            Num { text: row.procs; width: 80px; color: #24231f; }
                            Num { text: row.cpu; width: 100px; color: row.hot ? #b0172d : #24231f; }
                            Num { text: row.memory; width: 120px; color: #24231f; }
                        }
                        Rectangle { height: 1px; background: #dedad2; }
                        }
                        }
                    }
                }
            }
        }
    }
}

/// Builds an SVG path for the trace, in a 590 x 100 view box.
fn trace_path(history: &std::collections::VecDeque<f32>) -> String {
    let mut d = String::with_capacity(HISTORY * 14);
    for (i, v) in history.iter().enumerate() {
        let x = 590.0 * i as f32 / (HISTORY - 1) as f32;
        let y = 100.0 - v.clamp(0.0, 100.0);
        d.push_str(&format!("{}{x:.1} {y:.1} ", if i == 0 { "M" } else { "L" }));
    }
    d
}

fn push(ui: &MainWindow, s: &Sampler) {
    ui.set_process_count(s.process_count as i32);
    ui.set_cpu_now(SharedString::from(format!("{:.0} %", s.total_cpu)));
    ui.set_trace(SharedString::from(trace_path(&s.cpu_history)));
    ui.set_pen_y(
        100.0
            - s.cpu_history
                .back()
                .copied()
                .unwrap_or(0.0)
                .clamp(0.0, 100.0),
    );
    let rows: Vec<AppRow> = s
        .apps
        .iter()
        .take(40)
        .map(|a| AppRow {
            name: a.name.as_str().into(),
            procs: a.processes.to_string().into(),
            cpu: format!("{:.1}%", a.cpu).into(),
            memory: format_mb(a.memory_mb).into(),
            hot: a.cpu >= 25.0,
        })
        .collect();
    ui.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let mut sampler = Sampler::new();
    push(&ui, &sampler);

    let notified = ui.window().set_rendering_notifier(|state, _| {
        if matches!(state, slint::RenderingState::AfterRendering) {
            proto_common::report_first_frame();
        }
    });
    // The software renderer may not support rendering notifiers; then report from the
    // event loop right after the window is shown.
    if notified.is_err() {
        Timer::single_shot(Duration::ZERO, proto_common::report_first_frame);
    }

    let weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        sampler.sample();
        if let Some(ui) = weak.upgrade() {
            push(&ui, &sampler);
        }
    });
    ui.run()
}
