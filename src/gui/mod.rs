//! The window: one screen with this device, the devices around it and the
//! activity, plus settings, a file browser and a text composer.

mod icons;
pub mod picker;
mod theme;
mod view;

use crate::cli::Args;
use crate::config::{Config, RunOnly, ThemeChoice};
use crate::engine::{
    Answer, Device, Engine, Event, IncomingRequest, Options, Payload, TransferId, TransferInfo, TransferState,
};
use crate::identity::Identity;
use iced::widget::text_editor;
use iced::{keyboard, window, Subscription, Task};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;
use tokio::sync::mpsc;

/// What the process hands to the window at start-up.
pub struct Launch {
    pub cfg: Config,
    pub config_dir: PathBuf,
    pub identity: Identity,
    pub args: Args,
    pub events_tx: mpsc::UnboundedSender<Event>,
    pub events_rx: mpsc::UnboundedReceiver<Event>,
    pub screenshot: Option<PathBuf>,
    pub demo: Option<String>,
}

static LAUNCH: Mutex<Option<Launch>> = Mutex::new(None);
static EVENTS: Mutex<Option<mpsc::UnboundedReceiver<Event>>> = Mutex::new(None);

const FONT: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");

pub fn run(launch: Launch) -> iced::Result {
    *LAUNCH.lock().unwrap() = Some(launch);
    let size = std::env::var("LOCALSEND_GUI_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some(iced::Size::new(w.parse().ok()?, h.parse().ok()?))
        })
        .unwrap_or(iced::Size::new(760.0, 700.0));
    let mut settings = window::Settings {
        size,
        min_size: Some(iced::Size::new(480.0, 520.0)),
        ..Default::default()
    };
    // Needs the patched iced in third_party/ on the BSDs (see README).
    #[cfg(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly"))]
    {
        settings.platform_specific.application_id = APP_ID.to_string();
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd", target_os = "netbsd", target_os = "openbsd", target_os = "dragonfly")))]
    let _ = &mut settings;
    iced::application(App::boot, App::update, App::view)
        .title(|_: &App| "LocalSend".to_string())
        .subscription(App::subscription)
        .theme(|app: &App| theme::theme(app.colors()))
        .font(FONT)
        .default_font(iced::Font::with_name("Inter"))
        .window(settings)
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Main,
    Settings,
    Browse,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Send,
    Receive,
}

/// Why the file browser is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseFor {
    /// Choose what to send; with a device, send right away.
    Items(Option<String>),
    DownloadFolder,
}

#[derive(Debug, Clone)]
pub enum Item {
    Transfer(Box<Transfer>),
    Message { key: u64, alias: String, text: String },
}

#[derive(Debug, Clone)]
pub struct Transfer {
    pub info: TransferInfo,
    pub state: TransferState,
    pub detail: String,
    pub done: u64,
}

pub struct PinPrompt {
    pub transfer: TransferId,
    pub peer: String,
    pub input: String,
    pub wrong: bool,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Started(Result<Engine, String>),
    Engine(Event),
    SystemTheme(iced::theme::Mode),
    FilesHovered,
    HoverEnded,
    FileDropped(PathBuf),
    Escape,
    Enter,
    Shortcut(Shortcut),

    PickItems,
    OpenText,
    PasteClipboard,
    Clipboard(Option<String>),
    ClearStaged,
    DeviceClicked(String),
    Rescan,
    SwitchMode(Mode),

    AddIpOpen,
    AddIpInput(String),
    AddIpSubmit,
    AddIpResult(Result<Device, String>),

    CancelTransfer(TransferId),
    Dismiss(u64),
    ClearFinished,
    OpenFolder,
    OpenSupport,
    Copy(String),
    DismissNotice,

    Answer(String, Answer),
    TrustToggle(bool),
    PinInput(String),
    PinSubmit,
    PinCancel,

    OpenSettings,
    CloseSettings,
    AliasInput(String),
    PortInput(String),
    PinSetting(String),
    HttpsToggle(bool),
    AutoAcceptToggle(bool),
    ThemePick(ThemeChoice),
    PickDownload,
    RemoveTrusted(String),
    SaveSettings,
    RetryStart,

    Browse(picker::Msg),
    TextEdit(text_editor::Action),
    TextUse,
    TextCancel,

    Snap,
    Shot(window::Screenshot),
    Noop,
}

#[derive(Debug, Clone, Copy)]
pub enum Shortcut {
    Pick,
    Paste,
    Settings,
    Rescan,
    Device(usize),
}

pub struct App {
    cfg: Config,
    run_only: RunOnly,
    draft: Config,
    port_text: String,
    config_dir: PathBuf,
    identity: Identity,
    events_tx: mpsc::UnboundedSender<Event>,
    rt: tokio::runtime::Handle,
    screenshot: Option<PathBuf>,

    engine: Option<Engine>,
    /// Engines replaced by a restart: a send they started may still run.
    replaced: Vec<Engine>,
    starting: bool,
    engine_error: Option<String>,
    port: u16,
    addresses: Vec<String>,

    devices: Vec<Device>,
    staged: Vec<PathBuf>,
    staged_text: Option<String>,
    items: Vec<Item>,
    next_key: u64,
    incoming: VecDeque<IncomingRequest>,
    trust_next: bool,
    pin_prompt: Option<PinPrompt>,

    screen: Screen,
    mode: Mode,
    system_dark: Option<bool>,
    hover: bool,
    notice: Option<String>,
    add_ip: Option<String>,
    add_ip_busy: bool,
    browse: Option<picker::Picker>,
    browse_for: BrowseFor,
    text: text_editor::Content,
}

const ADD_IP_ID: &str = "add-ip";
const PIN_ID: &str = "pin";

impl App {
    fn boot() -> (App, Task<Msg>) {
        let launch = LAUNCH.lock().unwrap().take().expect("launch data");
        let Launch { mut cfg, config_dir, identity, args, events_tx, events_rx, screenshot, demo } = launch;
        *EVENTS.lock().unwrap() = Some(events_rx);
        let run_only = RunOnly::apply(&mut cfg, args.alias.clone(), args.port, args.download.clone());
        let mut app = App {
            draft: cfg.clone(),
            port_text: cfg.port.to_string(),
            cfg,
            run_only,
            config_dir,
            identity,
            events_tx,
            rt: tokio::runtime::Handle::current(),
            screenshot,
            engine: None,
            replaced: Vec::new(),
            starting: true,
            engine_error: None,
            port: 0,
            addresses: Vec::new(),
            devices: Vec::new(),
            staged: args.files.clone(),
            staged_text: None,
            items: Vec::new(),
            next_key: 1 << 40,
            incoming: VecDeque::new(),
            trust_next: false,
            pin_prompt: None,
            screen: Screen::Main,
            mode: if args.receive { Mode::Receive } else { Mode::Send },
            system_dark: None,
            hover: false,
            notice: None,
            add_ip: None,
            add_ip_busy: false,
            browse: None,
            browse_for: BrowseFor::Items(None),
            text: text_editor::Content::new(),
        };
        let mut tasks = vec![iced::system::theme().map(Msg::SystemTheme)];
        if let Some(scenario) = demo {
            app.starting = false;
            app.demo(&scenario);
        } else {
            tasks.push(app.start_engine(None));
        }
        if app.screenshot.is_some() {
            tasks.push(Task::perform(
                async {
                    let ms = std::env::var("LOCALSEND_GUI_DELAY").ok().and_then(|v| v.parse().ok()).unwrap_or(1500);
                    std::thread::sleep(std::time::Duration::from_millis(ms))
                },
                |_| Msg::Snap,
            ));
        }
        (app, Task::batch(tasks))
    }

    pub fn colors(&self) -> theme::Colors {
        let dark = match self.cfg.theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            // Without a system answer (no desktop portal on OpenBSD): dark.
            ThemeChoice::System => self.system_dark.unwrap_or(true),
        };
        theme::colors(dark)
    }

    /// Starts the engine, after stopping `old` when restarting.
    fn start_engine(&mut self, old: Option<Engine>) -> Task<Msg> {
        self.starting = true;
        self.engine_error = None;
        let cfg = self.cfg.clone();
        let identity = self.identity.clone();
        let tx = self.events_tx.clone();
        let rt = self.rt.clone();
        // iced runs futures on its own threads: the engine needs the tokio runtime.
        Task::perform(
            async move {
                let job = rt.spawn(async move {
                    if let Some(old) = old {
                        old.stop().await;
                    }
                    Engine::start(cfg, identity, Options::default(), tx).await.map_err(|e| format!("{e:#}"))
                });
                job.await.unwrap_or_else(|e| Err(e.to_string()))
            },
            Msg::Started,
        )
    }

    fn subscription(&self) -> Subscription<Msg> {
        Subscription::batch([
            Subscription::run(engine_events),
            iced::system::theme_changes().map(Msg::SystemTheme),
            iced::event::listen_with(|event, status, _| match event {
                iced::Event::Window(window::Event::FileHovered(_)) => Some(Msg::FilesHovered),
                iced::Event::Window(window::Event::FilesHoveredLeft) => Some(Msg::HoverEnded),
                iced::Event::Window(window::Event::FileDropped(path)) => Some(Msg::FileDropped(path)),
                iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. })
                    if status == iced::event::Status::Ignored =>
                {
                    use keyboard::key::Named;
                    match key.as_ref() {
                        keyboard::Key::Named(Named::Escape) => Some(Msg::Escape),
                        keyboard::Key::Named(Named::Enter) => Some(Msg::Enter),
                        keyboard::Key::Character(c) if modifiers.command() => match c {
                            "o" => Some(Msg::Shortcut(Shortcut::Pick)),
                            "v" => Some(Msg::Shortcut(Shortcut::Paste)),
                            "," => Some(Msg::Shortcut(Shortcut::Settings)),
                            "r" => Some(Msg::Shortcut(Shortcut::Rescan)),
                            _ => None,
                        },
                        keyboard::Key::Character(c) if modifiers.is_empty() => {
                            c.parse::<usize>().ok().filter(|n| (1..=9).contains(n)).map(|n| Msg::Shortcut(Shortcut::Device(n - 1)))
                        }
                        _ => None,
                    }
                }
                _ => None,
            }),
        ])
    }

    fn notice(&mut self, text: impl Into<String>) {
        self.notice = Some(text.into());
    }

    /// The running engine and the ones it replaced. A transfer id is known to
    /// one of them at most.
    fn engines(&self) -> impl Iterator<Item = &Engine> {
        self.engine.iter().chain(&self.replaced)
    }

    fn has_staged(&self) -> bool {
        !self.staged.is_empty() || self.staged_text.is_some()
    }

    fn stage_paths(&mut self, paths: Vec<PathBuf>) {
        self.staged_text = None;
        for p in paths {
            if !self.staged.contains(&p) {
                self.staged.push(p);
            }
        }
    }

    /// Sends the staged items to a device.
    fn send_to(&mut self, fingerprint: &str) {
        let Some(engine) = self.engine.clone() else {
            self.notice("The app is not ready to send yet.");
            return;
        };
        let payload = if let Some(text) = &self.staged_text {
            Payload::Text(text.clone())
        } else if !self.staged.is_empty() {
            Payload::Paths(self.staged.clone())
        } else {
            return;
        };
        match engine.send(fingerprint, payload, None) {
            Ok(_) => {
                self.staged.clear();
                self.staged_text = None;
            }
            // Keep what was chosen: the user can pick another device.
            Err(e) => self.notice(e),
        }
    }

    fn sorted_devices(&self) -> Vec<&Device> {
        let mut d: Vec<&Device> = self.devices.iter().collect();
        d.sort_by(|a, b| a.alias.to_lowercase().cmp(&b.alias.to_lowercase()).then_with(|| a.fingerprint.cmp(&b.fingerprint)));
        d
    }

    fn transfer_mut(&mut self, id: TransferId) -> Option<&mut Transfer> {
        self.items.iter_mut().find_map(|i| match i {
            Item::Transfer(t) if t.info.id == id => Some(&mut **t),
            _ => None,
        })
    }

    fn on_event(&mut self, event: Event) -> Task<Msg> {
        match event {
            Event::Device(device) => match self.devices.iter_mut().find(|d| d.fingerprint == device.fingerprint) {
                Some(existing) => *existing = device,
                None => self.devices.push(device),
            },
            Event::Request(request) => {
                self.incoming.push_back(request);
            }
            Event::RequestWithdrawn(id) => {
                // The tick was meant for the request on screen, not the next one.
                if self.incoming.front().is_some_and(|r| r.id == id) {
                    self.trust_next = false;
                }
                self.incoming.retain(|r| r.id != id);
            }
            Event::Message { alias, text } => {
                self.next_key += 1;
                self.items.insert(0, Item::Message { key: self.next_key, alias, text });
            }
            Event::TransferNew(info) => {
                if let Some(t) = self.transfer_mut(info.id) {
                    t.info = info;
                } else {
                    self.items.insert(
                        0,
                        Item::Transfer(Box::new(Transfer { info, state: TransferState::Waiting, detail: String::new(), done: 0 })),
                    );
                }
            }
            Event::TransferState { id, state, detail } => {
                if let TransferState::PinRequired { wrong } = &state {
                    let peer = self.transfer_mut(id).map(|t| t.info.peer.clone()).unwrap_or_default();
                    self.pin_prompt = Some(PinPrompt { transfer: id, peer, input: String::new(), wrong: *wrong });
                    if let Some(t) = self.transfer_mut(id) {
                        t.state = state;
                    }
                    return iced::widget::operation::focus(PIN_ID);
                }
                if let Some(t) = self.transfer_mut(id) {
                    t.state = state;
                    t.detail = detail;
                }
            }
            Event::Progress { id, done } => {
                if let Some(t) = self.transfer_mut(id) {
                    t.done = done;
                }
            }
            Event::Trusted { fingerprint, alias } => {
                self.cfg.trust(&fingerprint, &alias);
                self.draft.trust(&fingerprint, &alias);
                self.save_config();
            }
            Event::Notice(text) => self.notice(text),
        }
        Task::none()
    }

    fn save_config(&mut self) {
        if let Err(e) = self.run_only.to_save(&self.cfg).save(&self.config_dir) {
            self.notice(format!("Could not save settings: {e:#}"));
        }
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            Msg::Started(Ok(engine)) => {
                self.starting = false;
                self.port = engine.port();
                self.addresses = engine.local_addresses();
                engine.update_runtime_config(&self.cfg);
                self.engine = Some(engine);
                // A file given on the command line waits for a device.
            }
            Msg::Started(Err(e)) => {
                self.starting = false;
                self.engine_error = Some(e);
            }
            Msg::RetryStart => return self.start_engine(None),
            Msg::Engine(event) => return self.on_event(event),
            Msg::SystemTheme(mode) => {
                self.system_dark = match mode {
                    iced::theme::Mode::Dark => Some(true),
                    iced::theme::Mode::Light => Some(false),
                    iced::theme::Mode::None => None,
                };
            }
            Msg::FilesHovered => self.hover = self.screen == Screen::Main,
            Msg::HoverEnded => self.hover = false,
            Msg::FileDropped(path) => {
                self.hover = false;
                if self.screen == Screen::Main {
                    self.mode = Mode::Send;
                    self.stage_paths(vec![path]);
                }
            }
            Msg::Escape => {
                if let Some(request) = self.incoming.front().cloned() {
                    return self.update(Msg::Answer(request.id, Answer::Decline));
                }
                if self.pin_prompt.is_some() {
                    return self.update(Msg::PinCancel);
                }
                if self.add_ip.is_some() {
                    self.add_ip = None;
                } else {
                    match self.screen {
                        Screen::Browse => return self.update(Msg::Browse(picker::Msg::Cancel)),
                        Screen::Settings => self.screen = Screen::Main,
                        Screen::Text => return self.update(Msg::TextCancel),
                        Screen::Main => self.notice = None,
                    }
                }
            }
            Msg::Enter => {
                if let Some(request) = self.incoming.front().cloned() {
                    let answer = if self.trust_next { Answer::AcceptAndTrust } else { Answer::Accept };
                    return self.update(Msg::Answer(request.id, answer));
                }
            }
            Msg::Shortcut(s) => {
                if !self.incoming.is_empty() || self.pin_prompt.is_some() || self.screen != Screen::Main {
                    if let (Shortcut::Settings, Screen::Main) = (s, self.screen) {
                        return self.update(Msg::OpenSettings);
                    }
                    return Task::none();
                }
                match s {
                    Shortcut::Pick => return self.update(Msg::PickItems),
                    Shortcut::Paste => return self.update(Msg::PasteClipboard),
                    Shortcut::Settings => return self.update(Msg::OpenSettings),
                    Shortcut::Rescan => return self.update(Msg::Rescan),
                    Shortcut::Device(i) => {
                        let fp = self.sorted_devices().get(i).map(|d| d.fingerprint.clone());
                        if let Some(fp) = fp {
                            return self.update(Msg::DeviceClicked(fp));
                        }
                    }
                }
            }

            Msg::PickItems => {
                self.mode = Mode::Send;
                return self.open_browser(BrowseFor::Items(None));
            }
            Msg::OpenText => {
                self.mode = Mode::Send;
                self.screen = Screen::Text;
                self.text = text_editor::Content::with_text(self.staged_text.as_deref().unwrap_or(""));
            }
            Msg::PasteClipboard => return iced::clipboard::read().map(Msg::Clipboard),
            Msg::Clipboard(text) => match text.filter(|t| !t.is_empty()) {
                Some(t) => {
                    self.mode = Mode::Send;
                    self.staged.clear();
                    self.staged_text = Some(t);
                }
                None => self.notice("The clipboard has no text."),
            },
            Msg::ClearStaged => {
                self.staged.clear();
                self.staged_text = None;
            }
            Msg::DeviceClicked(fp) => {
                if self.has_staged() {
                    self.send_to(&fp);
                } else {
                    return self.open_browser(BrowseFor::Items(Some(fp)));
                }
            }
            Msg::Rescan => {
                if let Some(engine) = &self.engine {
                    engine.rescan();
                    self.notice("Looking for devices...");
                }
            }
            Msg::SwitchMode(mode) => self.mode = mode,

            Msg::AddIpOpen => {
                self.add_ip = Some(String::new());
                return iced::widget::operation::focus(ADD_IP_ID);
            }
            Msg::AddIpInput(s) => self.add_ip = Some(s),
            Msg::AddIpSubmit => {
                let (Some(host), Some(engine)) = (self.add_ip.clone(), self.engine.clone()) else { return Task::none() };
                if host.trim().is_empty() || self.add_ip_busy {
                    return Task::none();
                }
                self.add_ip_busy = true;
                let rt = self.rt.clone();
                return Task::perform(
                    async move { rt.spawn(async move { engine.add_host(&host).await }).await.unwrap_or_else(|e| Err(e.to_string())) },
                    Msg::AddIpResult,
                );
            }
            Msg::AddIpResult(result) => {
                self.add_ip_busy = false;
                match result {
                    Ok(device) => {
                        if let Some(host) = self.add_ip.take() {
                            let host = host.trim().to_string();
                            if !self.cfg.manual_hosts.contains(&host) {
                                self.cfg.manual_hosts.push(host);
                                self.draft.manual_hosts = self.cfg.manual_hosts.clone();
                                self.save_config();
                                if let Some(engine) = &self.engine {
                                    engine.update_runtime_config(&self.cfg);
                                }
                            }
                        }
                        self.notice(format!("Found {}.", device.alias));
                        match self.devices.iter_mut().find(|d| d.fingerprint == device.fingerprint) {
                            Some(d) => *d = device,
                            None => self.devices.push(device),
                        }
                    }
                    Err(e) => self.notice(e),
                }
            }

            Msg::CancelTransfer(id) => {
                for engine in self.engines() {
                    engine.cancel(id);
                }
            }
            Msg::Dismiss(key) => self.items.retain(|i| match i {
                Item::Transfer(t) => t.info.id != key,
                Item::Message { key: k, .. } => *k != key,
            }),
            Msg::ClearFinished => self.items.retain(|i| match i {
                Item::Transfer(t) => !t.state.is_final(),
                Item::Message { .. } => false,
            }),
            Msg::OpenFolder => {
                let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
                if std::process::Command::new(opener).arg(&self.cfg.download_dir).spawn().is_err() {
                    let dir = self.cfg.download_dir.display().to_string();
                    self.notice(format!("Files are in {dir}"));
                }
            }
            Msg::OpenSupport => {
                let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
                let url = support_url(self.colors().dark);
                if std::process::Command::new(opener).arg(&url).spawn().is_err() {
                    self.notice(format!("Open {url} in a browser"));
                }
            }
            Msg::Copy(text) => return iced::clipboard::write(text),
            Msg::DismissNotice => self.notice = None,

            Msg::Answer(id, answer) => {
                if let Some(engine) = &self.engine {
                    engine.answer(&id, answer);
                }
                self.incoming.retain(|r| r.id != id);
                self.trust_next = false;
            }
            Msg::TrustToggle(on) => self.trust_next = on,
            Msg::PinInput(s) => {
                if let Some(p) = &mut self.pin_prompt {
                    p.input = s;
                }
            }
            Msg::PinSubmit => {
                if let Some(p) = self.pin_prompt.take() {
                    for engine in self.engines() {
                        engine.retry_with_pin(p.transfer, p.input.trim().to_string());
                    }
                }
            }
            Msg::PinCancel => {
                if let Some(p) = self.pin_prompt.take() {
                    for engine in self.engines() {
                        engine.cancel(p.transfer);
                    }
                }
            }

            Msg::OpenSettings => {
                self.draft = self.cfg.clone();
                self.port_text = self.cfg.port.to_string();
                self.screen = Screen::Settings;
            }
            Msg::CloseSettings => self.screen = Screen::Main,
            Msg::AliasInput(s) => self.draft.alias = s,
            Msg::PortInput(s) => self.port_text = s,
            Msg::PinSetting(s) => self.draft.pin = s,
            Msg::HttpsToggle(b) => self.draft.https = b,
            Msg::AutoAcceptToggle(b) => self.draft.auto_accept_trusted = b,
            Msg::ThemePick(t) => self.draft.theme = t,
            Msg::PickDownload => return self.open_browser(BrowseFor::DownloadFolder),
            Msg::RemoveTrusted(fp) => self.draft.trusted.retain(|t| t.fingerprint != fp),
            Msg::SaveSettings => return self.save_settings(),

            Msg::Browse(m) => {
                let Some(browser) = &mut self.browse else { return Task::none() };
                if let Some(result) = browser.update(m) {
                    self.browse = None;
                    match (std::mem::replace(&mut self.browse_for, BrowseFor::Items(None)), result) {
                        (BrowseFor::DownloadFolder, Some(dirs)) => {
                            if let Some(dir) = dirs.into_iter().next() {
                                self.draft.download_dir = dir;
                            }
                            self.screen = Screen::Settings;
                        }
                        (BrowseFor::DownloadFolder, None) => self.screen = Screen::Settings,
                        (BrowseFor::Items(target), Some(paths)) => {
                            self.screen = Screen::Main;
                            self.stage_paths(paths);
                            if let Some(fp) = target {
                                self.send_to(&fp);
                            }
                        }
                        (BrowseFor::Items(_), None) => self.screen = Screen::Main,
                    }
                }
            }
            Msg::TextEdit(action) => self.text.perform(action),
            Msg::TextUse => {
                let text = self.text.text();
                let text = text.trim_end_matches('\n').to_string();
                self.staged.clear();
                self.staged_text = (!text.trim().is_empty()).then_some(text);
                self.screen = Screen::Main;
            }
            Msg::TextCancel => self.screen = Screen::Main,

            Msg::Snap => return iced::window::latest().and_then(window::screenshot).map(Msg::Shot),
            Msg::Shot(shot) => {
                if let Some(path) = &self.screenshot {
                    if let Err(e) = write_png(path, &shot) {
                        eprintln!("screenshot failed: {e}");
                    }
                }
                std::process::exit(0);
            }
            Msg::Noop => {}
        }
        Task::none()
    }

    fn open_browser(&mut self, purpose: BrowseFor) -> Task<Msg> {
        let (mode, start) = match &purpose {
            BrowseFor::DownloadFolder => (picker::Mode::Folder, self.draft.download_dir.clone()),
            BrowseFor::Items(_) => (picker::Mode::Items, dirs::home_dir().unwrap_or_default()),
        };
        self.browse = Some(picker::Picker::new(mode, start));
        self.browse_for = purpose;
        self.screen = Screen::Browse;
        Task::none()
    }

    fn save_settings(&mut self) -> Task<Msg> {
        let alias = self.draft.alias.trim().to_string();
        if alias.is_empty() {
            self.notice("The device name cannot be empty.");
            return Task::none();
        }
        let port: u16 = match self.port_text.trim().parse() {
            Ok(p) if p > 0 => p,
            _ => {
                self.notice("The port must be a number from 1 to 65535.");
                return Task::none();
            }
        };
        let mut new = self.draft.clone();
        new.alias = alias;
        new.port = port;
        new.pin = new.pin.trim().to_string();
        let restart = new.alias != self.cfg.alias
            || new.port != self.cfg.port
            || new.https != self.cfg.https
            || new.pin != self.cfg.pin;
        self.cfg = new;
        self.save_config();
        self.screen = Screen::Main;
        if restart {
            self.devices.clear();
            let old = self.engine.take();
            self.replaced.extend(old.clone());
            return self.start_engine(old);
        }
        if let Some(engine) = &self.engine {
            engine.update_runtime_config(&self.cfg);
        }
        Task::none()
    }

    /// Fake content for screenshots: no network.
    fn demo(&mut self, scenario: &str) {
        use crate::engine::{DeviceKind, Direction};
        self.port = 53317;
        self.addresses = vec!["192.168.1.24".into()];
        // Nothing of this machine may show up in a screenshot.
        self.cfg.alias = "My Laptop".into();
        self.cfg.download_dir = PathBuf::from("~/Downloads");
        self.draft = self.cfg.clone();
        let dev = |fp: &str, alias: &str, model: &str, kind, host: &str| Device {
            fingerprint: fp.into(),
            alias: alias.into(),
            model: Some(model.into()),
            kind,
            host: host.into(),
            port: 53317,
            secure: true,
        };
        if scenario != "empty" {
            self.devices = vec![
                dev("a", "Pixel 9", "Google", DeviceKind::Mobile, "192.168.1.31"),
                dev("b", "Studio Mac", "macOS", DeviceKind::Desktop, "192.168.1.40"),
                dev("c", "Living room PC", "Windows", DeviceKind::Desktop, "192.168.1.52"),
                dev("d", "Anna's iPhone", "Apple", DeviceKind::Mobile, "192.168.1.61"),
                dev("e", "Browser", "Firefox", DeviceKind::Web, "192.168.1.77"),
                dev("f", "nas", "Linux", DeviceKind::Server, "192.168.1.5"),
            ];
        }
        let info = |id, dir, peer: &str, title: &str, files, bytes| TransferInfo { id, direction: dir, peer: peer.into(), title: title.into(), files, bytes };
        let mut push = |info: TransferInfo, state, detail: &str, done| {
            self.items.push(Item::Transfer(Box::new(Transfer { info, state, detail: detail.into(), done })));
        };
        match scenario {
            "main" | "request" | "receive" | "settings" | "picker" | "text" | "light" => {
                push(info(1, Direction::Send, "Studio Mac", "holiday-photos", 48, 412_000_000), TransferState::Active, "", 163_000_000);
                push(info(2, Direction::Receive, "Pixel 9", "IMG_2041.jpg", 1, 3_400_000), TransferState::Done, "Saved 1 file to Downloads in 0.4s", 3_400_000);
                push(info(3, Direction::Send, "Living room PC", "invoice.pdf", 1, 120_000), TransferState::Declined, "", 0);
                self.items.push(Item::Message { key: 9, alias: "Anna's iPhone".into(), text: "https://localsend.org".into() });
            }
            _ => {}
        }
        match scenario {
            "request" => {
                self.incoming.push_back(IncomingRequest {
                    id: "s1".into(),
                    alias: "Pixel 9".into(),
                    fingerprint: "a".into(),
                    verified: true,
                    files: vec![("IMG_2042.jpg".into(), 3_100_000), ("IMG_2043.jpg".into(), 2_800_000), ("notes.txt".into(), 1_200)],
                    bytes: 5_901_200,
                });
            }
            "receive" => self.mode = Mode::Receive,
            "settings" => {
                self.draft = self.cfg.clone();
                self.draft.trusted.push(crate::config::Trusted { fingerprint: "a".into(), alias: "Pixel 9".into() });
                self.screen = Screen::Settings;
            }
            "picker" => {
                // A made-up folder, so no real file names are shown.
                let root = std::env::temp_dir().join(format!("localsend-gui-demo-{}", std::process::id()));
                for d in ["Documents", "Music", "Pictures", "Projects", "Videos"] {
                    let _ = std::fs::create_dir_all(root.join(d));
                }
                for (f, n) in [("notes.txt", 1200u64), ("report.pdf", 482_000), ("slides.key", 9_300_000), ("holiday.zip", 52_000_000)] {
                    let _ = std::fs::File::create(root.join(f)).and_then(|file| file.set_len(n));
                }
                let mut browser = picker::Picker::new(picker::Mode::Items, root.clone());
                browser.input = "~".into();
                browser.selected.insert(root.join("report.pdf"));
                browser.selected.insert(root.join("Pictures"));
                self.browse = Some(browser);
                self.screen = Screen::Browse;
            }
            "text" => {
                self.text = text_editor::Content::with_text("Meet at 6 pm, the door code is 4821.");
                self.screen = Screen::Text;
            }
            "staged" => {
                self.staged = vec![PathBuf::from("/tmp/report.pdf"), PathBuf::from("/tmp/slides.key")];
            }
            "light" => self.cfg.theme = ThemeChoice::Light,
            _ => {}
        }
    }
}

fn engine_events() -> impl iced::futures::Stream<Item = Msg> {
    iced::stream::channel(64, async |mut out: iced::futures::channel::mpsc::Sender<Msg>| {
        use iced::futures::SinkExt;
        let rx = EVENTS.lock().unwrap().take();
        if let Some(mut rx) = rx {
            while let Some(event) = rx.recv().await {
                if out.send(Msg::Engine(event)).await.is_err() {
                    break;
                }
            }
        }
        std::future::pending::<()>().await;
    })
}

fn write_png(path: &std::path::Path, shot: &window::Screenshot) -> anyhow::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, shot.size.width, shot.size.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&shot.rgba)?;
    Ok(())
}

/// Show the "Support the project" entry in Settings. It only opens a page in
/// the system browser.
/// The Wayland app id / X11 class; the name of the .desktop file.
pub const APP_ID: &str = "io.github.jooray.localsend-gui";

pub const SUPPORT_ENABLED: bool = true;

/// The checkout page, opened in the system browser (the app makes no request
/// itself). Only language and theme go in the URL.
fn support_url(dark: bool) -> String {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let lang = match locale.get(..2) {
        Some("sk") => "sk",
        Some("cs") => "cs",
        _ => "en",
    };
    let theme = if dark { "dark" } else { "light" };
    format!("https://hackyourself.io/support/s/localsend-gui?lang={lang}&theme={theme}&ref=menu")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A window without a network, as the demo mode starts it.
    fn app(dir: &std::path::Path, args: Args) -> App {
        static BOOT: Mutex<()> = Mutex::new(());
        let _one = BOOT.lock().unwrap();
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        *LAUNCH.lock().unwrap() = Some(Launch {
            cfg: Config { alias: "Saved".into(), port: 4000, ..Config::default() },
            config_dir: dir.to_path_buf(),
            identity: Identity::generate().unwrap(),
            args,
            events_tx,
            events_rx,
            screenshot: None,
            demo: Some("empty".into()),
        });
        App::boot().0
    }

    fn request(id: &str) -> Event {
        Event::Request(IncomingRequest {
            id: id.into(),
            alias: id.into(),
            fingerprint: id.into(),
            verified: true,
            files: vec![],
            bytes: 0,
        })
    }

    #[tokio::test]
    async fn the_trust_tick_belongs_to_the_request_on_screen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path(), Args::default());
        let _ = app.on_event(request("phone"));
        let _ = app.update(Msg::TrustToggle(true));
        let _ = app.on_event(request("stranger"));
        assert!(app.trust_next, "a second request must not untick the first");
        let _ = app.on_event(Event::RequestWithdrawn("phone".into()));
        assert!(!app.trust_next, "the tick for the phone must not trust the stranger");
    }

    #[tokio::test]
    async fn options_for_one_run_are_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let args = Args { alias: Some("Once".into()), port: Some(5000), download: Some("/tmp/once".into()), ..Args::default() };
        let mut app = app(dir.path(), args);
        app.cfg.alias = "Once".into(); // the demo renames the device
        app.cfg.download_dir = "/tmp/once".into();
        let _ = app.on_event(Event::Trusted { fingerprint: "ab".into(), alias: "Phone".into() });
        let saved = Config::load(dir.path()).unwrap();
        assert!(saved.is_trusted("ab"));
        assert_eq!((saved.alias.as_str(), saved.port), ("Saved", 4000));
        assert_eq!(saved.download_dir, Config::default().download_dir);
        // A value typed in the settings is meant to stay.
        app.cfg.alias = "Typed".into();
        app.save_config();
        assert_eq!(Config::load(dir.path()).unwrap().alias, "Typed");
    }
}
