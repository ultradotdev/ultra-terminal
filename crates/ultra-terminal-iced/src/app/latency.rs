//! Opt-in, isolated packaged benchmark. Readback includes GPU screenshot cost,
//! but excludes hardware input dispatch and display scanout.
use super::*;

pub(super) struct Probe {
    count: usize,
    readback: bool,
    samples: Vec<(f64, Option<f64>)>,
    started: Instant,
    sent: Option<Instant>,
    echo_ms: Option<f64>,
    scope: Option<TerminalTabScope>,
}

impl Probe {
    pub(super) fn new(mode: &LaunchMode) -> Option<Self> {
        if mode.workbench_scenario() != Some(WorkbenchPreviewScenario::TerminalPerformance) {
            return None;
        }
        let count = std::env::var("ULTRA_LATENCY_SAMPLES")
            .ok()?
            .parse::<usize>()
            .ok()?
            .clamp(1, 12000);
        Some(Self {
            count,
            readback: std::env::var_os("ULTRA_ECHO_ONLY").is_none(),
            samples: Vec::new(),
            started: Instant::now(),
            sent: None,
            echo_ms: None,
            scope: None,
        })
    }

    pub(super) fn frame_ready(&mut self) {
        if let (Some(sent), Some(echo)) = (self.sent.take(), self.echo_ms.take()) {
            self.samples.push((
                echo,
                self.readback.then(|| sent.elapsed().as_secs_f64() * 1000.0),
            ));
        }
    }
}

impl App {
    pub(super) fn latency_tick(&mut self) -> Task<Message> {
        let Some(probe) = &self.capture.latency else {
            return Task::none();
        };
        if probe.samples.len() == probe.count {
            eprintln!(
                "ULTRA_RESULT {}",
                serde_json::json!({"elapsed_s":probe.started.elapsed().as_secs_f64(),"samples_ms":probe.samples})
            );
            return iced::exit();
        }
        if probe.sent.is_some_and(|t| t.elapsed().as_secs() > 5)
            || (probe.samples.is_empty() && probe.started.elapsed().as_secs() > 15)
        {
            eprintln!("ULTRA_TIMEOUT at {}", probe.samples.len());
            return iced::exit();
        }
        if probe.sent.is_some() || probe.started.elapsed().as_secs() < 2 {
            return Task::none();
        }
        let Some(scope) = self.focused_terminal_tab_scope() else {
            return Task::none();
        };
        if probe.scope.is_some_and(|id| id != scope) {
            return iced::exit();
        }
        if probe.scope.is_none()
            && !self
                .terminal_snapshot(scope)
                .is_some_and(|s| s.plain_text().contains("Ultra Terminal performance probe"))
        {
            return Task::none();
        }
        let probe = self.capture.latency.as_mut().unwrap();
        probe.scope = Some(scope);
        probe.sent = Some(Instant::now());
        let key = keyboard::Key::Character("z".into());
        let physical_key = keyboard::key::Physical::Code(keyboard::key::Code::KeyZ);
        let location = keyboard::Location::Standard;
        let modifiers = keyboard::Modifiers::empty();
        Task::batch([
            self.handle_keyboard(keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key.clone(),
                physical_key,
                location,
                modifiers,
                text: Some("z".into()),
                repeat: false,
            }),
            self.handle_keyboard(keyboard::Event::KeyReleased {
                key: key.clone(),
                modified_key: key,
                physical_key,
                location,
                modifiers,
            }),
        ])
    }

    pub(super) fn latency_readback(&mut self) -> Task<Message> {
        let Some(probe) = &self.capture.latency else {
            return Task::none();
        };
        let (Some(sent), Some(scope), None) = (probe.sent, probe.scope, probe.echo_ms) else {
            return Task::none();
        };
        let marker = format!("echo-{:06}", probe.samples.len() + 1);
        if let Some(id) = self.window.state.active_window()
            && self
                .terminal_snapshot(scope)
                .is_some_and(|s| s.plain_text().contains(&marker))
        {
            self.capture.latency.as_mut().unwrap().echo_ms =
                Some(sent.elapsed().as_secs_f64() * 1000.0);
            let probe = self.capture.latency.as_mut().unwrap();
            if !probe.readback {
                probe.frame_ready();
                return Task::none();
            }
            return window::screenshot(id).map(|_| Message::LatencyFrame);
        }
        Task::none()
    }
}
