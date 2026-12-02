use crate::app::{CancelRun, ClearOutput, Run};
use crate::views::status_bar::status_bar;
use crate::views::tab::Tab;
use gpui_kit::component::{ActiveTheme, StyledExt};
use gpui_kit::*;
use tinker_core::runtime::{Runtime, TargetSpec};

pub const KEY_CONTEXT: &str = "Workspace";

/// The window content: tabs (one for now) and the status bar.
pub struct Workspace {
    pub runtime: Runtime,
    pub tabs: Vec<Entity<Tab>>,
    pub active: usize,
}

impl Workspace {
    pub fn new(
        runtime: Runtime,
        spec: TargetSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut workspace = Self {
            runtime,
            tabs: Vec::new(),
            active: 0,
        };
        workspace.add_tab(spec, tinker_core::SAMPLE_CODE, window, cx);
        workspace
    }

    /// Opens a tab on `spec` and makes it active.
    pub fn add_tab(
        &mut self,
        spec: TargetSpec,
        code: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Tab> {
        let runtime = self.runtime.clone();
        let tab = cx.new(|cx| Tab::new(runtime, spec, code, window, cx));
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        self.tabs.push(tab.clone());
        self.active = self.tabs.len() - 1;
        tab
    }

    pub fn active_tab(&self) -> &Entity<Tab> {
        &self.tabs[self.active]
    }

    fn with_tab(&self, cx: &mut Context<Self>, f: impl FnOnce(&mut Tab, &mut Context<Tab>)) {
        self.active_tab().update(cx, f);
    }
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = self.active_tab().clone();
        div()
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &Run, _, cx| this.with_tab(cx, Tab::run)))
            .on_action(cx.listener(|this, _: &CancelRun, _, cx| this.with_tab(cx, Tab::cancel)))
            .on_action(cx.listener(|this, _: &ClearOutput, _, cx| this.with_tab(cx, Tab::clear)))
            .v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(div().flex_1().min_h_0().p_3().child(tab.clone()))
            .child(status_bar(tab.read(cx), cx))
    }
}
