use super::*;
use model::{Form, Source};
use std::sync::Arc;
use store::{Snapshot, Store};
mod model;
mod store;

pub(crate) struct Document {
    store: Store,
    snapshot: Snapshot,
    entries: Vec<model::Entry>,
    backups: Vec<String>,
}
impl Document {
    fn load(store: Store) -> anyhow::Result<Self> {
        let snapshot = store.read()?;
        let backups = store.backups()?;
        let entries = model::entries(store.source, &snapshot.text);
        Ok(Self {
            store,
            snapshot,
            entries,
            backups,
        })
    }
}
#[derive(Clone)]
pub(crate) enum Action {
    Load(Source),
    Loaded(Result<Arc<Document>, String>),
    Edit(Option<usize>),
    Field(usize, String),
    Review(bool),
    Cancel,
    Back,
    Backup,
    Backups,
    Restore(String),
    Restored(Result<Arc<Snapshot>, String>),
    Apply,
    Open,
    Connect(usize),
}
#[derive(Default)]
pub(crate) struct State {
    root: PathBuf,
    source: Source,
    busy: bool,
    closed: bool,
    document: Option<Arc<Document>>,
    form: Option<Form>,
    recovery: bool,
    review: Option<(String, Arc<Snapshot>)>,
    error: Option<String>,
    notice: Option<&'static str>,
}

fn msg(action: Action) -> Message {
    Message::ShellConfig(action)
}
impl State {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            ..Self::default()
        }
    }
    // Synthetic data only, including in a signed build running the isolated fixture.
    pub fn preview(&mut self, edit: bool) {
        let source = Source::Ssh;
        let snapshot=Snapshot{text:"Host staging\n  HostName staging.example.org\n  User dev\n  Port 22\n  IdentityFile ~/.ssh/id_ed25519\n\nHost build\n  HostName build.example.org\n  ProxyJump staging\n".into(),mode:Some(0o600)};
        let entries = model::entries(source, &snapshot.text);
        self.source = source;
        self.form = edit.then(|| Form {
            index: Some(0),
            values: entries[0].values.clone(),
        });
        self.document = Some(Arc::new(Document {
            store: Store::new(source, self.root.join(".ssh/config"), &self.root),
            snapshot,
            entries,
            backups: vec![],
        }));
    }

    pub fn close(&mut self) {
        self.closed = true;
        self.document = None;
        self.review = None;
        self.form = None;
        self.recovery = false;
        self.notice = None;
        self.error = None;
    }
    pub fn open(&mut self) -> ControllerResult<Message> {
        self.closed = false;
        if self.form.is_some() || self.review.is_some() {
            ControllerResult::none()
        } else {
            self.update(Action::Load(self.source))
        }
    }
    fn run<T: Send + Sync + 'static>(
        &mut self,
        work: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        done: fn(Result<Arc<T>, String>) -> Action,
    ) -> ControllerResult<Message> {
        self.busy = true;
        ControllerResult::task(Task::perform(
            helpers::blocking(move || work().map(Arc::new).map_err(|e| format!("{e:#}"))),
            move |r| msg(done(r)),
        ))
    }
    pub fn update(&mut self, action: Action) -> ControllerResult<Message> {
        use Action::*;
        if self.busy && !matches!(action, Loaded(_) | Restored(_)) {
            return ControllerResult::none();
        }
        if self.closed && matches!(action, Loaded(_) | Restored(_)) {
            self.busy = false;
            return ControllerResult::none();
        }
        self.error = None;
        match action {
            Load(source) => {
                self.source = source;
                self.form = None;
                self.review = None;
                self.document = None;
                self.notice = None;
                self.recovery = false;
                let root = self.root.clone();
                return self.run(
                    move || Document::load(Store::new(source, source.path()?, &root)),
                    Loaded,
                );
            }
            Loaded(result) => {
                self.busy = false;
                match result {
                    Ok(d) => {
                        self.document = Some(d);
                        self.form = None;
                        self.review = None;
                    }
                    Err(e) => {
                        self.error = Some(e);
                        self.notice = None;
                    }
                }
            }
            Restored(result) => {
                self.busy = false;
                if self.document.is_none() {
                    return self.update(Load(self.source));
                }
                match result {
                    Ok(snapshot) => self.review = Some(("Restore backup".into(), snapshot)),
                    Err(e) => self.error = Some(e),
                }
            }
            _ => {
                self.notice = None;
                let Some(doc) = self.document.clone() else {
                    return ControllerResult::none();
                };
                match action {
                    Edit(index) => {
                        self.form = Some(Form {
                            index,
                            values: index
                                .and_then(|i| doc.entries.get(i))
                                .map(|e| e.values.clone())
                                .unwrap_or_default(),
                        });
                    }
                    Field(n, s) => {
                        if let Some(field) = self.form.as_mut().and_then(|f| f.values.get_mut(n)) {
                            *field = s
                        }
                    }
                    Cancel => {
                        self.form = None;
                        self.review = None;
                        self.recovery = false;
                    }
                    Back => self.review = None,
                    Review(remove) => {
                        if let Some(f) = &self.form {
                            match model::change(self.source, &doc.snapshot.text, f, remove) {
                                Ok(text) if text == doc.snapshot.text => {
                                    self.error = Some("No changes to save".into())
                                }
                                Ok(text) => {
                                    let label = if remove {
                                        "Remove"
                                    } else if f.index.is_some() {
                                        "Update"
                                    } else {
                                        "Add"
                                    };
                                    self.review = Some((
                                        format!(
                                            "{label} {}",
                                            if remove {
                                                &doc.entries[f.index.unwrap()].name
                                            } else {
                                                &f.values[0]
                                            }
                                        ),
                                        Arc::new(Snapshot {
                                            text,
                                            mode: Some(doc.snapshot.mode.unwrap_or(0o600)),
                                        }),
                                    ));
                                }
                                Err(e) => self.error = Some(e.to_string()),
                            }
                        }
                    }
                    Backups => self.recovery = true,
                    Restore(id) => {
                        if doc.backups.contains(&id) {
                            return self.run(
                                move || doc.store.restore(&id, &store::key(false)?),
                                Restored,
                            );
                        }
                    }
                    Backup | Apply => {
                        let next = self.review.clone();
                        if matches!(action, Apply) != next.is_some() {
                            return ControllerResult::none();
                        }
                        self.notice = Some(if next.is_some() {
                            "Saved. Changes apply to new sessions."
                        } else {
                            "Encrypted backup created and verified."
                        });
                        return self.run(
                            move || {
                                let key = store::key(doc.backups.is_empty())?;
                                if let Some((_, next)) = next {
                                    doc.store.commit(&doc.snapshot, &next, &key)?;
                                } else {
                                    doc.store.backup(&doc.snapshot, &key)?;
                                }
                                Document::load(doc.store.clone())
                            },
                            Loaded,
                        );
                    }
                    Open => {
                        return ControllerResult::effect(AppEffect::Route(
                            AppRoute::ClosePreferences,
                        ))
                        .with_effect(AppEffect::Route(
                            AppRoute::Workbench(WorkbenchMessage::FileOpened(
                                doc.store.path.clone(),
                            )),
                        ));
                    }
                    Connect(n) => {
                        if let Some(entry) = doc.entries.get(n).filter(|e| e.connect) {
                            return ControllerResult::effect(AppEffect::Route(
                                AppRoute::ClosePreferences,
                            ))
                            .with_effect(AppEffect::Route(
                                AppRoute::ConnectSsh(entry.name.clone()),
                            ));
                        }
                    }
                    _ => {}
                }
            }
        }
        ControllerResult::none()
    }
}

fn date(id: &str) -> String {
    let seconds = (id
        .trim_end_matches(".utb")
        .parse::<u64>()
        .unwrap_or_default()
        / 1_000_000_000) as libc::time_t;
    let mut time = std::mem::MaybeUninit::uninit();
    // SAFETY: localtime_r initializes the supplied tm on success.
    unsafe {
        if libc::localtime_r(&seconds, time.as_mut_ptr()).is_null() {
            return id.into();
        }
        let t = time.assume_init();
        format!(
            "{:04}-{:02}-{:02}  {:02}:{:02}:{:02}",
            1900 + t.tm_year,
            1 + t.tm_mon,
            t.tm_mday,
            t.tm_hour,
            t.tm_min,
            t.tm_sec
        )
    }
}

impl State {
    pub fn view(&self) -> Element<'_, Message> {
        use Action::*;
        use ActionKind::*;
        use iced::widget::{column, row, space, text};
        let action_button = |label: &'static str, action, kind| {
            controls::preference_action_button(label, msg(action), kind)
        };
        let mut content = column![controls::section_heading(
            "Shell & Connections",
            "Manage startup files and OpenSSH hosts. Changes apply to new sessions."
        )]
        .spacing(Metrics::SPACE_3);
        if !self.busy && self.form.is_none() && self.review.is_none() && !self.recovery {
            content = content.push(controls::PreferenceSegmentedControl::view(Source::ALL.map(
                |source| controls::SegmentSpec {
                    label: source.label(),
                    selected: self.source == source,
                    message: msg(Load(source)),
                },
            )));
        }
        if self.busy {
            return content
                .push(text("Working…").size(Typography::SECONDARY))
                .into();
        }
        if let Some(error) = &self.error {
            content = content.push(
                iced::widget::container(text(error.as_str()).size(Typography::SECONDARY))
                    .padding(Metrics::SPACE_2)
                    .style(palette::inline_error),
            );
        }
        if let Some(notice) = self.notice {
            content = content.push(text(notice).size(Typography::SECONDARY));
        }
        let Some(doc) = &self.document else {
            return content
                .push(action_button("Reload", Load(self.source), Neutral))
                .into();
        };
        let ssh = self.source == Source::Ssh;
        content = content.push(
            text(doc.store.path.display().to_string())
                .size(Typography::SECONDARY)
                .color(palette::text_muted()),
        );
        if let Some((label, next)) = &self.review {
            content = content.push(text(label.as_str()).size(Typography::TITLE));
            if self.recovery {
                let summary = if next.mode.is_none() {
                    "This backup predates the file. Restoring it will remove the current file."
                        .into()
                } else {
                    let names = model::entries(self.source, &next.text)
                        .into_iter()
                        .map(|e| e.name)
                        .take(20)
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!(
                        "Replace the entire file ({} → {} lines). Definitions in backup: {}",
                        doc.snapshot.text.lines().count(),
                        next.text.lines().count(),
                        names
                    )
                };
                content = content.push(text(summary).size(Typography::PRIMARY));
            } else {
                let (old, new) = changed_lines(&doc.snapshot.text, &next.text);
                for (prefix, lines) in [("−", old), ("+", new)] {
                    for line in lines {
                        content = content
                            .push(text(format!("{prefix}  {line}")).size(Typography::PRIMARY));
                    }
                }
            }
            let kind = if self.recovery || label.starts_with("Remove ") {
                Danger
            } else {
                Primary
            };
            let confirm = if self.recovery { "Restore" } else { "Save" };
            let actions = row![
                action_button("Back", Back, Neutral),
                action_button(confirm, Apply, kind)
            ]
            .spacing(Metrics::SPACE_2);
            return content.push(controls::setting_row(
                "Automatic backup",
                "Ultra encrypts the current version first. The key stays in your login Keychain.",
                actions.into(),
            )).into();
        }
        if self.recovery {
            let mut actions = row![].spacing(Metrics::SPACE_2);
            if doc.snapshot.mode.is_some() {
                actions = actions.push(action_button("Back up now", Backup, Primary));
            }
            content = content.push(controls::setting_row(
                "Encrypted backups",
                "Up to ten versions per file. Review before restoring.",
                actions.push(action_button("Done", Cancel, Neutral)).into(),
            ));
            if doc.backups.is_empty() {
                content = content.push(text("No backups yet.").size(Typography::SECONDARY));
            }
            for id in &doc.backups {
                content = content.push(
                    row![
                        text(date(id)).size(Typography::PRIMARY),
                        space().width(Length::Fill),
                        action_button("Review", Restore(id.clone()), Neutral)
                    ]
                    .align_y(Alignment::Center),
                );
            }
            return content.into();
        }
        if let Some(f) = &self.form {
            let labels = if ssh {
                [
                    "Host alias",
                    "Host name",
                    "User (optional)",
                    "Port (optional)",
                    "Identity file path (optional)",
                ]
            } else {
                ["Alias", "Command", "", "", ""]
            };
            let ids = [
                "shell-name",
                "shell-value",
                "shell-user",
                "shell-port",
                "shell-identity",
            ];
            for (n, label) in labels
                .into_iter()
                .enumerate()
                .filter(|(_, s)| !s.is_empty())
            {
                content = content.push(
                    column![
                        text(label).size(Typography::SECONDARY),
                        controls::text_field(label, &f.values[n], ids[n], move |s| msg(Field(
                            n, s
                        )))
                        .width(Length::Fill)
                    ]
                    .spacing(Metrics::SPACE_1),
                );
            }
            let mut actions = row![].spacing(Metrics::SPACE_2);
            if f.index.is_some() {
                actions = actions.push(action_button("Remove", Review(true), Danger));
            }
            return content
                .push(
                    actions
                        .push(space().width(Length::Fill))
                        .push(action_button("Cancel", Cancel, Neutral))
                        .push(action_button("Review changes", Review(false), Primary)),
                )
                .into();
        }
        let mut tools = row![action_button(
            if ssh { "Add host" } else { "Add alias" },
            Edit(None),
            Primary
        )]
        .spacing(Metrics::SPACE_2);
        if doc.snapshot.mode.is_some() {
            tools = tools.push(action_button("Open source", Open, Neutral));
        }
        content = content.push(
            tools
                .push(action_button("Backups", Backups, Neutral))
                .push(action_button("Reload", Load(self.source), Neutral)),
        );
        if doc.snapshot.mode.is_none() {
            content = content.push(
                text("This file will be created on your first save.").size(Typography::SECONDARY),
            );
        } else {
            let hint = if ssh {
                "Only hosts in this file are listed. Open the source for advanced settings."
            } else {
                "Values stay hidden until editing. Use Backups before editing the source directly."
            };
            content = content.push(
                text(hint)
                    .size(Typography::SECONDARY)
                    .color(palette::text_muted()),
            );
        }
        for (n, entry) in doc.entries.iter().enumerate() {
            let mut actions = row![].spacing(Metrics::SPACE_1);
            if entry.editable {
                actions = actions.push(action_button("Edit", Edit(Some(n)), Neutral));
            }
            if entry.connect {
                actions = actions.push(action_button("Connect", Connect(n), Neutral));
            }
            content = content.push(controls::setting_row(
                &entry.name,
                if entry.connect && !entry.values[1].is_empty() {
                    entry.values[1].as_str()
                } else {
                    entry.kind
                },
                actions.into(),
            ));
        }
        content.into()
    }
}
fn changed_lines<'a>(a: &'a str, b: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let mut a: Vec<_> = a.lines().collect();
    let mut b: Vec<_> = b.lines().collect();
    let same = a.iter().zip(&b).take_while(|(l, r)| l == r).count();
    a.drain(..same);
    b.drain(..same);
    while !a.is_empty() && a.last() == b.last() {
        a.pop();
        b.pop();
    }
    (a, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ssh_edits_require_review_and_cancelling_preserves_the_original() {
        let mut state = State::default();
        state.preview(true);
        state.update(Action::Field(3, "2202".into()));
        state.update(Action::Review(false));
        let doc = state.document.as_ref().unwrap();
        let change = &state.review.as_ref().unwrap().1;
        let (removed, added) = changed_lines(&doc.snapshot.text, &change.text);
        assert!(removed.iter().any(|s| s.contains("Port 22")));
        assert!(added.iter().any(|s| s.contains("Port 2202")));
        assert!(change.text.ends_with("  ProxyJump staging\n"));
        state.update(Action::Back);
        state.update(Action::Cancel);
        assert!(state.review.is_none() && state.form.is_none());
        assert!(
            !state
                .document
                .as_ref()
                .unwrap()
                .snapshot
                .text
                .contains("2202")
        );
        state.close();
        assert!(state.document.is_none());
    }
}
