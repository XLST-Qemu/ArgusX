//! The process page's distribution view: the machine's load as area.
//!
//! Blocks come from the list's own rows (`argus_view_logic::treemap`), so the
//! search and the filters apply to both alike and pressing a block selects its
//! row. One panel measures processor time or private memory.
use super::*;

use argus_view_logic::treemap as layout;
use argus_view_logic::treemap::tiles::{self, Metric, Share};

/// Minimum share of the heaviest block to be drawn on its own.
const MIN_SHARE: f64 = 0.002;

fn block_key(block: &tiles::Block, rows: &[Row]) -> String {
    match block.share {
        Share::Program(index) => rows[index].key.clone(),
        Share::Filtered => "filtered".into(),
        Share::Unattributed => "unattributed".into(),
        Share::Idle => "idle".into(),
        Share::Other(_) => "other".into(),
    }
}

fn memory_text(bytes: f64) -> String {
    let gb = bytes / 1_073_741_824.;
    if gb >= 1. {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", bytes / 1_048_576.)
    }
}

impl Desktop {
    /// The distribution view: one block per program row, and neutral blocks
    /// for the rest of the machine so the areas add up to the whole.
    pub(in crate::frontend) fn treemap_view(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.nav.palette;
        let Some(snapshot) = self.snapshot.clone() else {
            return div().size_full().into_any_element();
        };
        let metric = if self.process.treemap_metric == "memory" {
            Metric::Memory
        } else {
            Metric::Cpu
        };
        let blocks = tiles::blocks(&self.process.rows, &snapshot, metric);
        let items: Vec<layout::Item> = blocks
            .iter()
            .map(|block| layout::Item {
                key: block_key(block, &self.process.rows),
                weight: block.weight,
            })
            .collect();
        let placed = layout::squarify(&items, MIN_SHARE);
        let selected = self.process.selected.get("processes").cloned();
        let dark = p.dark;

        let mut view = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded(px(6.))
            .bg(p.layer);

        for (block, place) in blocks.iter().zip(placed) {
            let (title, value, row_key) = match block.share {
                Share::Program(index) => {
                    let row = &self.process.rows[index];
                    let value = match metric {
                        Metric::Cpu => format!("{:.1}%", block.weight),
                        Metric::Memory => memory_text(block.weight),
                    };
                    (row.title.clone(), value, Some(row.key.clone()))
                }
                Share::Filtered => (
                    label("processes.treemap.filtered"),
                    String::new(),
                    None,
                ),
                Share::Unattributed => (
                    label("processes.treemap.unattributed"),
                    String::new(),
                    None,
                ),
                Share::Idle => (label("processes.treemap.idle"), String::new(), None),
                Share::Other(count) => (
                    tr!("processes.treemap.other", count = count),
                    String::new(),
                    None,
                ),
            };
            let is_selected = row_key
                .as_deref()
                .is_some_and(|key| selected.as_deref() == Some(key));
            let colour = match block.share {
                Share::Program(index) => {
                    let hue = (index as f32 * 0.618_034) % 1.;
                    hsla(hue, 0.42, if dark { 0.34 } else { 0.76 }, 1.)
                }
                Share::Idle => p.layer,
                _ => p.control_face,
            };
            let (w, h) = (place.rect.w, place.rect.h);
            let show_text = w > 0.075 && h > 0.055;
            let id = SharedString::from(format!("treemap:{}", place.key));
            let mut tile = div()
                .id(id)
                .absolute()
                .left(relative(place.rect.x as f32))
                .top(relative(place.rect.y as f32))
                .w(relative(w as f32))
                .h(relative(h as f32))
                .overflow_hidden()
                .bg(colour)
                .border_1()
                .border_color(if is_selected {
                    p.accent
                } else {
                    hsla(0., 0., 0., if dark { 0.35 } else { 0.09 })
                });
            if let Some(key) = row_key {
                let hover_key = key.clone();
                let _ = hover_key;
                tile = tile
                    .cursor_pointer()
                    .hover(|style| style.border_color(p.accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(FrontendAction::Select(key.clone()), window, cx);
                    }));
            }
            if show_text {
                tile = tile
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(1.))
                    .px(px(6.))
                    .child(
                        div()
                            .truncate()
                            .text_size(theme::font(11.5))
                            .font_weight(theme::LABEL_WEIGHT)
                            .text_color(p.ink)
                            .child(title),
                    )
                    .when(!value.is_empty(), |d| {
                        d.child(
                            div()
                                .truncate()
                                .text_size(theme::font(10.5))
                                .text_color(p.muted)
                                .child(value),
                        )
                    });
            }
            view = view.child(tile);
        }

        if blocks.is_empty() {
            view = view.child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(theme::font(12.))
                    .text_color(p.muted)
                    .child(label("processes.treemap.empty")),
            );
        }
        view.into_any_element()
    }
}
