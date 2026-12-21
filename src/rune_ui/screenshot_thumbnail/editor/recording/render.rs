use rune::tok::space;
use rune::{El, Spring, SpringPair, SurfaceFit, Transition, el};

use super::super::{Clip, Editor, Layout, Sessions, Shot, clamp_panel, zoom};
use super::shell::{self, Action};
use super::{Recording, panels, timeline};
use crate::desktop::i18n::{tr, tr_fill};
use crate::rune_ui::capture_capsule::surface::measure;
use crate::rune_ui::controls::{METRICS, Paint};

const MAX_WIDTH: f32 = 920.0;
const CLEARANCE: f32 = 16.0;
const POPOVER_GAP: f32 = 4.0;

pub(super) fn translate(key: &'static str) -> String {
    tr(key).to_owned()
}

impl Recording {
    fn slots(&self, editor: &Editor, insets: rune::ChromeInsets) -> shell::Layout {
        let [sw, sh] = editor.screen;
        let width = (sw - 2.0 * CLEARANCE).clamp(1.0, MAX_WIDTH);
        let metrics = shell::Metrics::current();
        let inner = width - 2.0 * metrics.edge;
        let geometry = self.geometry(inner);
        let slots = |height| {
            metrics.layout(
                width,
                height,
                geometry.precision_height(),
                geometry.height(),
                insets,
            )
        };
        let [w, h] = self.dimensions;
        let picture = inner * h.max(1) as f32 / w.max(1) as f32;
        slots(
            picture
                .min(sh - 2.0 * CLEARANCE - slots(0.0).size[1])
                .max(1.0),
        )
    }

    /// The card flight lands on the fitted picture, including for vertical video.
    pub(in super::super) fn layout(&self, editor: &Editor, insets: rune::ChromeInsets) -> Layout {
        let slots = self.slots(editor, insets);
        let [w, h] = slots.size;
        let [sw, sh] = editor.screen;
        let pos = editor.pos.unwrap_or([(sw - w) * 0.5, (sh - h) * 0.5]);
        let [x, y] = clamp_panel(pos, slots.size, editor.screen);
        let [ix, iy, iw, ih] = slots.preview;
        let [pw, ph] = self.dimensions.map(|n| n.max(1) as f32);
        let fit = (iw / pw).min(ih / ph);
        Layout {
            panel: [x, y, w, h],
            image: [
                ix + (iw - pw * fit) * 0.5,
                iy + (ih - ph * fit) * 0.5,
                pw * fit,
                ph * fit,
            ],
            transport: slots.transport,
            strip: slots.timeline,
            words: slots.footer,
            fit,
            ..Layout::default()
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(in super::super) fn view(
        &self,
        p: Paint,
        editor: &Editor,
        clip: &Clip,
        shot: &Shot,
        panel: El,
        reduced: bool,
        insets: rune::ChromeInsets,
    ) -> El {
        let layout = self.slots(editor, insets);
        let current = self.picture_current(clip);
        let mut preview = el().key("shot").w_full().h_full().fill(p.k.c.black);
        if current {
            preview = preview.pixels_fit(shot.image.pixels(), SurfaceFit::Fit);
        }
        #[cfg(target_os = "macos")]
        if !current {
            let message = if self.picture.failed {
                tr("Couldn't play recording")
            } else {
                tr("Updating preview…")
            };
            preview = preview.fill(p.k.c.bg_base).center().child(
                rune::text(message)
                    .role("status")
                    .font(p.description())
                    .color(p.muted()),
            );
        }
        let mut preview = zoom::panel_shot(editor, preview);
        if current
            && !editor.zooming()
            && let Some(player) = clip.movie()
        {
            preview = preview.child(
                el().key("movie")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .video(player, SurfaceFit::Fit),
            );
        }
        let selection = self.status(editor);
        let data = self.shell_data(editor, clip, &selection);
        let mut slots = self.timeline_slots(p, layout, clip, preview);
        if !reduced {
            slots.precision = slots.precision.map(|strip| {
                strip
                    .key("recording-precision-frames")
                    .transition(Transition::opacity().springs(SpringPair::new(
                        Spring::new(0.17, 0.0),
                        Spring::new(0.11, 0.0),
                    )))
            });
        }
        let bindings = shell::Bindings {
            tr,
            dispatch: Editor::recording_action,
            rename: |s| &mut s.recording.as_mut().expect("mounted recording").rename,
        };
        let panel = panel
            .border(p.hair, p.k.c.border_weak)
            .child(shell::view(p, layout, data, slots, bindings));
        self.menu(p, layout, editor, panel)
    }

    fn menu(&self, p: Paint, layout: shell::Layout, editor: &Editor, panel: El) -> El {
        let [left, top, width, height] = layout.header;
        let (_, trail) = shell::header_chrome_insets(left, layout.insets);
        let stacked = height > METRICS.row_h_compact + 1.0;
        let popover_trail = if stacked
            && !(layout.insets.trailing > 0.0
                && layout.insets.height > top + height - METRICS.row_h_compact)
        {
            0.0
        } else {
            trail
        };
        let header_menu_x = (left + width - popover_trail - panels::AUDIO_W).max(left);
        let footer = layout.footer[1] - POPOVER_GAP;
        let dispatch = Editor::recording_panel;
        match &self.open {
            Some(Action::Layers) => panel.child(
                panels::layers(p, self.edit.layers, translate, dispatch)
                    .absolute(header_menu_x, top + height + POPOVER_GAP),
            ),
            Some(Action::Audio) => panel.child(
                panels::audio(p, &self.tracks(), translate, dispatch)
                    .absolute(header_menu_x, top + height + POPOVER_GAP),
            ),
            Some(Action::Shortcuts) => panel.child(
                panels::shortcuts(p, translate, dispatch)
                    .focusable(true)
                    .absolute(left, footer - panels::SHORTCUTS_H),
            ),
            Some(Action::Send) => {
                let Some(list) = &editor.send else {
                    return panel;
                };
                let search = panels::Search {
                    field: &self.search,
                    selected: list.selected,
                    sessions: match &list.sessions {
                        Sessions::Loading => panels::Sessions::Loading,
                        Sessions::Failed => panels::Sessions::Failed,
                        Sessions::Ready(items) => panels::Sessions::Ready(items),
                    },
                };
                panel.child(
                    panels::send_to(
                        p,
                        search,
                        |s: &mut Editor| Some(&mut s.recording.as_mut()?.search),
                        translate,
                        dispatch,
                    )
                    .absolute(send_popover_x(p, layout), footer - panels::SEND_H),
                )
            }
            _ => panel,
        }
    }

    fn status(&self, editor: &Editor) -> String {
        if let Some((_, share)) = editor.exporting {
            return format!("{} {:.0}%", tr("Exporting…"), share * 100.0);
        }
        if let Some((note, _)) = &editor.note {
            return note.clone();
        }
        let [start, end] = self.edit.trim();
        tr_fill(
            "{}s selected",
            &format!("{:.2}", (end - start) as f64 / 1_000_000.0),
        )
    }

    fn decoded_strip<'a>(&'a self, clip: &'a Clip, width: f32) -> Option<Vec<timeline::Frame<'a>>> {
        let decoder = self.frames.as_ref()?;
        let times = self.visible_strip_times(width);
        if times.is_empty() {
            return None;
        }
        Some(
            times
                .into_iter()
                .map(|at| timeline::Frame {
                    at_us: at,
                    shot: decoder.shot_at(at).or_else(|| self.frame(clip, at)),
                    label: "",
                })
                .collect(),
        )
    }

    fn timeline_slots(
        &self,
        p: Paint,
        layout: shell::Layout,
        clip: &Clip,
        preview: El,
    ) -> shell::Slots {
        let frames = self
            .decoded_strip(clip, layout.timeline[2])
            .unwrap_or_else(|| {
                if !self.picture_current(clip) {
                    return Vec::new();
                }
                clip.frames
                    .iter()
                    .map(|(ms, shot)| timeline::Frame {
                        at_us: ms.saturating_mul(1000),
                        shot: Some(shot),
                        label: "",
                    })
                    .collect()
            });
        let views = if layout.precision.is_some() && !clip.playing {
            self.frames
                .as_ref()
                .and_then(|frames| frames.precision_frames())
        } else {
            None
        };
        let times = layout.precision.map(|_| match &views {
            Some(views) => std::array::from_fn(|i| views[i].at_us),
            None => self.neighbors(),
        });
        let labels = times.map(|times| {
            times.map(|at| tr_fill("Frame {}", &(self.edit.frame_at_us(at) + 1).to_string()))
        });
        let precision = times.zip(labels.as_ref()).map(|(times, labels)| {
            std::array::from_fn(|i| {
                let shot = views
                    .as_ref()
                    .and_then(|views| views[i].shot)
                    .or_else(|| self.frame(clip, times[i]));
                timeline::Frame {
                    at_us: times[i],
                    shot,
                    label: &labels[i],
                }
            })
        });
        let hover_us = self.hover.unwrap_or_default();
        let hover_label = format!("{:.2}s", hover_us as f64 / 1_000_000.0);
        let data = timeline::View {
            width: layout.timeline[2],
            duration_us: self.edit.duration_us(),
            trim: self.edit.trim(),
            playhead_us: self.edit.time_us(),
            step_us: self.step_us(),
            zoom: self.edit.zoom(),
            pan_us: self.pan_us,
            frames: &frames,
            waves: self.waves(),
            precision: precision.as_ref(),
            hover: self.hover.map(|at_us| timeline::Frame {
                at_us,
                shot: self
                    .frames
                    .as_ref()
                    .and_then(|frames| frames.hover_shot())
                    .or_else(|| self.frame(clip, at_us)),
                label: &hover_label,
            }),
            preview_offset: layout.timeline[1] - layout.preview[1] - layout.preview[3],
            show_grips: self.drag.is_some() || self.keyboard,
            labels: [tr("Playhead"), tr("Trim start"), tr("Trim end")],
        };
        shell::Slots {
            preview,
            precision: timeline::precision_view(p, &data, Editor::recording_timeline),
            timeline: timeline::view(p, &data, Editor::recording_timeline),
        }
    }
}

fn send_popover_x(p: Paint, layout: shell::Layout) -> f32 {
    let width = layout.size[0];
    let compact = width <= 530.0;
    let narrow = width <= 410.0;
    let pad = if narrow {
        6.0
    } else if compact {
        10.0
    } else {
        METRICS.row_px
    };
    let font = if compact {
        p.k.ty.text_xsmall_medium
    } else {
        p.label()
    };
    let export_width = measure(tr("Export"), font) + 2.0 * pad;
    let footer_right = layout.footer[0] + layout.footer[2];
    let send_right = footer_right - space::S2 - export_width;
    let edge = layout.header[0];
    let max_x = (width - edge - panels::SEND_W).max(edge);
    (send_right - panels::SEND_W).clamp(edge, max_x)
}

#[test]
fn send_menu_stays_above_its_button_as_sessions_arrive_and_filter() {
    use super::super::{Dest, tests::shot, view};

    let mut clip = Clip::new(
        "Example.mp4".into(),
        4500,
        vec![(0, shot([88, 46], 1.0))],
        vec![],
    );
    clip.pixels = [880, 460];
    let mut editor = Editor::default();
    editor.load_clip(clip, [1200.0, 960.0]);
    editor.start_recording_editor();
    let mut rt = crate::rune_ui::offscreen::runtime(
        editor,
        view::view,
        (1200.0, 960.0),
        rune::Env {
            system_dark: true,
            scale: 2.0,
        },
        rune::text::TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
    );
    rt.settle_all();
    rt.click("recording-send-button");
    rt.frame(0.0);
    let bounds = |rt: &rune::Runtime<Editor>| {
        ["recording-send", panels::SEARCH_KEY].map(|key| rt.presented(key).unwrap().0)
    };
    let loading = bounds(&rt);
    let [_, y, _, h] = loading[0];
    let button = rt.presented("recording-send-button").unwrap().0;
    assert!((button[1] - y - h - POPOVER_GAP).abs() < 1.0);

    rt.update(|s, tx| {
        s.send.as_mut().unwrap().sessions = Sessions::Ready(
            (0..10)
                .map(|i| Dest {
                    name: format!("Session {i}"),
                    session: i.to_string(),
                    folder: None,
                })
                .collect(),
        );
        tx.animated();
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(bounds(&rt), loading);
    rt.settle_all();
    assert_eq!(bounds(&rt), loading);
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("z".into()),
        mods: rune::Mods::NONE,
    });
    rt.frame(0.0);
    assert_eq!(rt.state.recording.as_ref().unwrap().search.text, "z");
    assert_eq!(bounds(&rt), loading);
}
