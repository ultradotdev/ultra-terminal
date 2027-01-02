use super::*;
use iced::widget::{container, opaque, row, stack, text};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use ultra_terminal_core::buffer::{self, Cells, Span, Viewport};

pub(super) struct Find {
    pub scope: PtyTabScope,
    query: String,
    case: bool,
    regex: bool,
    active: usize,
    hits: Arc<Vec<Span>>,
    status: String,
    cancel: Arc<AtomicBool>,
}
impl Drop for Find {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed)
    }
}
#[derive(Clone)]
pub(crate) enum Action {
    Query(String),
    Case,
    Regex,
    Step(bool),
    Close,
    Found(Arc<AtomicBool>, Result<Arc<Vec<Span>>, String>),
}
impl App {
    pub(super) fn open_terminal_find(&mut self) -> Task<Message> {
        let Some(scope) = self.focused_pty_scope() else {
            return Task::none();
        };
        if self
            .workbench
            .terminal_find
            .as_ref()
            .is_none_or(|f| f.scope != scope)
        {
            self.workbench.terminal_find = Some(Find {
                scope,
                query: String::new(),
                case: false,
                regex: false,
                active: 0,
                hits: Arc::default(),
                status: String::new(),
                cancel: Arc::default(),
            });
        }
        iced::widget::operation::focus("terminal-find")
    }
    pub(super) fn update_terminal_find(&mut self, action: Action) -> Task<Message> {
        let Some(scope) = self.workbench.terminal_find.as_ref().map(|f| f.scope) else {
            return Task::none();
        };
        let Some(engine) = self.pty_runtime(scope).map(|rt| Arc::downgrade(&rt.engine)) else {
            return Task::none();
        };
        let focus = || iced::widget::operation::focus("terminal-find");
        let refocus = matches!(action, Action::Step(_) | Action::Case | Action::Regex);
        let f = self.workbench.terminal_find.as_mut().unwrap();
        match action {
            Action::Close => {
                self.workbench.terminal_find = None;
                return Task::none();
            }
            Action::Step(back) if !f.hits.is_empty() => {
                let n = f.hits.len();
                f.active = (f.active + if back { n - 1 } else { 1 }) % n;
            }
            Action::Found(token, result) => {
                if !Arc::ptr_eq(&token, &f.cancel) {
                    return Task::none();
                }
                match result {
                    Err(err) => {
                        f.status = err;
                        return Task::none();
                    }
                    Ok(hits) => {
                        f.active = hits.len().saturating_sub(1);
                        f.hits = hits;
                        f.status = String::new();
                    }
                }
                if f.hits.is_empty() {
                    f.status = "0 matches".into();
                    return Task::none();
                }
            }
            other => {
                match other {
                    Action::Query(q) => f.query = q,
                    Action::Regex => f.regex = !f.regex,
                    Action::Case => f.case = !f.case,
                    _ => return Task::none(),
                }
                f.cancel.store(true, Ordering::Relaxed);
                f.cancel = Arc::default();
                f.status.clear();
                f.hits = Arc::default();
                if f.query.is_empty() {
                    return iced::widget::operation::focus("terminal-find");
                }
                let (q, case, regex, token) = (f.query.clone(), f.case, f.regex, f.cancel.clone());
                f.status = "…".into();
                let task = Task::perform(
                    async move {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        let worker = token.clone();
                        let result = if token.load(Ordering::Relaxed) {
                            Err("Cancelled".into())
                        } else {
                            tokio::task::spawn_blocking(move || {
                                buffer::search(&engine, &q, case, regex, &worker).map(Arc::new)
                            })
                            .await
                            .unwrap_or_else(|_| Err("Search interrupted".into()))
                        };
                        Action::Found(token, result)
                    },
                    Message::TerminalFind,
                );
                return if refocus {
                    Task::batch([task, focus()])
                } else {
                    task
                };
            }
        }
        f.status = format!(
            "{}/{}{}",
            f.active + 1,
            f.hits.len(),
            if f.hits.len() == buffer::MAX_HITS {
                "+"
            } else {
                ""
            }
        );
        if let Some(e) = engine.upgrade()
            && let Ok(mut guard) = e.lock()
        {
            guard.reveal(f.hits[f.active]);
        }
        if refocus { focus() } else { Task::none() }
    }
    pub(super) fn terminal_matches(&self, scope: PtyTabScope, v: Viewport) -> Vec<(Cells, bool)> {
        self.workbench
            .terminal_find
            .as_ref()
            .filter(|f| f.scope == scope)
            .map(|f| v.visible_matches(&f.hits, f.active))
            .unwrap_or_default()
    }
    pub(super) fn with_terminal_find<'a>(
        &'a self,
        scope: PtyTabScope,
        body: Element<'a, Message>,
    ) -> Element<'a, Message> {
        let Some(f) = self
            .workbench
            .terminal_find
            .as_ref()
            .filter(|f| f.scope == scope)
        else {
            return body;
        };
        let btn = |label, action, on| {
            controls::action_button(
                label,
                Message::TerminalFind(action),
                if on {
                    ActionKind::Primary
                } else {
                    ActionKind::Neutral
                },
            )
        };
        let bar = row![
            controls::text_field("Find in terminal", &f.query, "terminal-find", |q| {
                Message::TerminalFind(Action::Query(q))
            }),
            text(&f.status).size(Typography::METADATA),
            btn("Aa", Action::Case, f.case),
            btn(".*", Action::Regex, f.regex),
            btn("↑", Action::Step(true), false),
            btn("↓", Action::Step(false), false),
            controls::icon_button(
                Icon::Close,
                "Close search (Esc)",
                Message::TerminalFind(Action::Close)
            )
        ]
        .align_y(Alignment::Center)
        .spacing(Metrics::SPACE_1);
        let popup = opaque(
            container(bar)
                .padding(Metrics::SPACE_2)
                .style(palette::raised_panel)
                .max_width(500),
        );
        stack![
            body,
            container(popup)
                .align_right(Length::Fill)
                .padding(Metrics::CONTENT_PADDING)
        ]
        .into()
    }
}

pub(super) fn desktop_notice(kind: i32) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn ultra_notice(kind: i32);
        }
        // Only constant codes cross the bridge. No PTY or workspace text.
        unsafe { ultra_notice(kind) }
    }
}
impl App {
    pub(super) fn background_notice(&mut self, state: workspace::Attention) {
        if self
            .workbench
            .last_notice
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.workbench.last_notice = Some(std::time::Instant::now());
        if self.window.focused {
            self.notify(
                format!("Background terminal · {}", state.label()),
                NotificationKind::Info,
            );
        } else if self.config.activity_notifications && !self.launch_mode.is_fixture() {
            desktop_notice(match state {
                workspace::Attention::Done => 1,
                workspace::Attention::Failed => 2,
                _ => 3,
            });
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandAction {
    Copy,
    Output,
    Select,
    Recall,
    Previous,
    Next,
}
impl CommandAction {
    pub(super) fn available(self, t: &workspace::TerminalTab) -> bool {
        let a = &t.activity;
        match self {
            Self::Copy => a.last_command.is_some(),
            Self::Recall => {
                a.last_command
                    .as_ref()
                    .is_some_and(|l| !l.raw.chars().any(char::is_control))
                    && !a.last_from_osc
                    && !t.has_active_process()
                    && t.is_running()
            }
            Self::Output | Self::Select => a.output.is_some(),
            Self::Previous => a.index.unwrap_or(a.previous.len()) > 0,
            Self::Next => a.index.is_some_and(|i| i + 1 < a.previous.len()),
        }
    }
}
impl App {
    pub(super) fn command_output(&mut self, action: CommandAction) -> Task<Message> {
        use CommandAction::*;
        let Some(scope) = self.focused_terminal_tab_scope() else {
            return Task::none();
        };
        let Some(tab) = self.terminal_tab_mut(scope).filter(|t| action.available(t)) else {
            return Task::none();
        };
        let a = &mut tab.activity;
        match action {
            Recall | Copy => {
                let command = a.last_command.as_ref().unwrap().raw.clone();
                if action == Copy {
                    return iced::clipboard::write(command);
                }
                // Shell metadata is untrusted. Never synthesize Return or send control bytes.
                self.request_paste(PtyTabScope::Terminal(scope), command);
                return Task::none();
            }
            Previous => a.index = Some(a.index.unwrap_or(a.previous.len()) - 1),
            Next => a.index = a.index.map(|n| n + 1),
            _ => {}
        }
        let span = match action {
            Previous | Next => a.previous[a.index.unwrap()],
            _ => a.output.unwrap(),
        };
        if let Ok(mut engine) = tab.runtime.engine.lock()
            && engine.viewport().contains(span)
        {
            if action == Output {
                return engine
                    .buffer_text(span)
                    .map_or_else(Task::none, iced::clipboard::write);
            }
            engine.reveal(span);
            if action == Select {
                tab.runtime.view.selection = Some(span)
            }
            return Task::none();
        }
        self.notify(
            "That output is no longer in scrollback",
            NotificationKind::Info,
        );
        Task::none()
    }
}
