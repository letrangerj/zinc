//! Show plugin buttons inside the existing PDF text selection card; plugin code never runs
//! on GPUI's render/input thread.
use super::*;
use zn_wasm_runtime::plugins::{ReaderPopupAction, ReaderPopupView};

pub(super) struct MountedPopup {
    view: ReaderPopupView,
    // Wait on a per-view signal instead of polling. Dropping this task cancels the wait.
    _wake: gpui::Task<()>,
}

impl ReaderView {
    pub(super) fn sync_plugin_popup_views(
        &self,
        popup_visible: bool,
        pane_w: f32,
        cx: &mut Context<Self>,
    ) {
        let mut views = self.plugin_popup_views.borrow_mut();
        let state = self.state.read(cx);
        if !popup_visible
            || self.reading_view
            || !is_reader_tab_visible(state, &self.attachment_key)
            || !self
                .selection
                .as_ref()
                .is_some_and(|s| !s.dragging && !s.is_note_pin && !s.text.trim().is_empty())
            || state.plugins.selection_popup_listeners.is_empty()
        {
            views.clear();
            return;
        }
        let Some(reader_host) = state.plugin_reader_host() else {
            views.clear();
            return;
        };
        let Some(params) = reader_host.pdf_popup_context(&self.attachment_key) else {
            // No text was published, e.g. a synthetic annotation fallback on a blank PDF.
            views.clear();
            return;
        };
        let Some(selection) = self.selection.as_ref() else {
            return;
        };
        if params["selection"]["text"].as_str() != Some(selection.text.as_str()) {
            views.clear();
            return;
        }

        let host = state.plugin_popup_runtime();
        let listeners = state.plugins.selection_popup_listeners.clone();
        let ui_host = state.try_plugin_ui_host();
        let width = (pane_w - 16.0).clamp(200.0, 644.0);
        views.retain(|mounted| {
            listeners
                .iter()
                .any(|(plugin, listener, generation)| mounted.view.belongs_to(&host, plugin, listener, *generation, &params))
        });
        for (plugin, listener, generation) in listeners {
            if let Some(existing) = views
                .iter_mut()
                .find(|v| v.view.belongs_to(&host, &plugin, &listener, generation, &params))
            {
                existing.view.update(&params, width);
            } else if let Some(ui) = ui_host.clone() {
                let view = ReaderPopupView::new(
                    host.clone(),
                    ui,
                    reader_host.clone(),
                    plugin,
                    listener,
                    generation,
                    self.attachment_key.clone(),
                    params.clone(),
                    width,
                );
                let signal = view.signal();
                let wake = cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
                    // A mount may complete before we first poll; start from generation zero
                    // to guarantee a redraw for that completed result too.
                    let mut seen = 0;
                    loop {
                        std::future::poll_fn(|cx| signal.poll_since(seen, cx)).await;
                        seen = signal.seen();
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                });
                views.push(MountedPopup { view, _wake: wake });
            }
        }
    }

    /// Test hook: the queued mounts, including those waiting for a busy runtime.
    #[doc(hidden)]
    pub fn plugin_popup_view_count_for_test(&self) -> usize {
        self.plugin_popup_views.borrow().len()
    }

    pub(super) fn render_plugin_popup_actions(
        &self,
        theme: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let views = self.plugin_popup_views.borrow();
        let mut buttons = Vec::new();
        for mounted in views.iter() {
            let instance = mounted.view.instance();
            for (index, action) in mounted.view.actions().into_iter().enumerate() {
                buttons.push(self.render_popup_button(instance, index, action, theme, cx));
            }
        }
        if buttons.is_empty() {
            return None;
        }
        Some(
            div()
                .id("reader-float-plugin-actions")
                .debug_selector(|| "reader-float-plugin-actions".into())
                .flex()
                .w_full()
                .min_w_0()
                .max_w(px(624.))
                .gap(px(4.))
                .pt(px(4.))
                .border_t_1()
                .border_color(theme.border_soft)
                .overflow_x_scroll()
                .children(buttons)
                .into_any_element(),
        )
    }

    fn render_popup_button(
        &self,
        instance: u64,
        index: usize,
        action: ReaderPopupAction,
        theme: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = safe_truncate_chars(&action.label, 80);
        let debug_handler = action.handler.clone();
        let disabled = action.disabled;
        let hover = with_alpha(theme.foreground, 0.06);
        div()
            .id(SharedString::from(format!(
                "reader-float-plugin-{instance}-{index}"
            )))
            .debug_selector(move || format!("reader-float-plugin-{debug_handler}").into())
            .flex()
            .flex_none()
            .max_w(px(220.))
            .overflow_hidden()
            .h(px(24.))
            .gap(px(4.))
            .px(px(7.))
            .items_center()
            .rounded(px(theme.radius_sm))
            .when(!disabled, |d| {
                d.cursor_pointer().hover(move |s| s.bg(hover))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if disabled {
                    return;
                }
                // The exact instance may already have disappeared or been replaced.
                if let Some(mounted) = this
                    .plugin_popup_views
                    .borrow()
                    .iter()
                    .find(|v| v.view.instance() == instance)
                {
                    mounted.view.press(&action);
                }
            }))
            .child(icon("puzzle", 12., theme.muted_foreground))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(11. * theme.scale))
                    .text_color(if disabled {
                        theme.muted_foreground
                    } else {
                        theme.foreground
                    })
                    .child(label),
            )
            .into_any_element()
    }
}
