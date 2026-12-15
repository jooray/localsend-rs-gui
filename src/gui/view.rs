//! Everything drawn on screen.

use super::icons::{icon, Icon};
use super::theme::{self, Colors, Kind};
use super::{App, Item, Mode, Msg, Screen, Transfer, ADD_IP_ID, PIN_ID};
use crate::config::ThemeChoice;
use crate::engine::{Answer, Device, DeviceKind, Direction, IncomingRequest, TransferState};
use crate::util::format_bytes;
use iced::widget::{
    button, checkbox, column, container, opaque, pick_list, progress_bar, row, scrollable, stack, text, text_editor, text_input,
    Space,
};
use iced::{Element, Fill, Length};

const CARD_W: f32 = 212.0;

fn label<'a>(s: impl text::IntoFragment<'a>, size: f32, color: iced::Color) -> iced::widget::Text<'a> {
    text(s).size(size).color(color)
}

fn btn<'a>(c: Colors, kind: Kind, content: impl Into<Element<'a, Msg>>, msg: Option<Msg>) -> iced::widget::Button<'a, Msg> {
    let b = button(content).padding([9, 16]).style(theme::button_style(c, kind));
    match msg {
        Some(m) => b.on_press(m),
        None => b,
    }
}

fn icon_label<'a>(i: Icon, s: &'a str, color: iced::Color) -> Element<'a, Msg> {
    row![icon(i, 18.0, color), text(s).size(15)].spacing(8).align_y(iced::Center).into()
}

fn device_icon(kind: DeviceKind) -> Icon {
    match kind {
        DeviceKind::Mobile => Icon::Phone,
        DeviceKind::Desktop => Icon::Desktop,
        DeviceKind::Web => Icon::Web,
        DeviceKind::Headless => Icon::Headless,
        DeviceKind::Server => Icon::Server,
    }
}

fn kind_name(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mobile => "Phone",
        DeviceKind::Desktop => "Computer",
        DeviceKind::Web => "Browser",
        DeviceKind::Headless => "Command line",
        DeviceKind::Server => "Server",
    }
}

impl App {
    pub(super) fn view(&self) -> Element<'_, Msg> {
        let c = self.colors();
        let body: Element<Msg> = match self.screen {
            Screen::Main => self.main_view(c),
            Screen::Settings => self.settings_view(c),
            Screen::Browse => match &self.browse {
                Some(b) => b.view(c).map(Msg::Browse),
                None => Space::new().into(),
            },
            Screen::Text => self.text_view(c),
        };
        let mut layers = stack![container(body).style(theme::page(c)).width(Fill).height(Fill)];
        if self.hover {
            layers = layers.push(
                container(container(label("Drop to add", 20.0, c.accent)).center(Fill).style(theme::drop_hint(c)).width(Fill).height(Fill))
                    .padding(14)
                    .width(Fill)
                    .height(Fill),
            );
        }
        if let Some(request) = self.incoming.front() {
            layers = layers.push(opaque(container(self.request_modal(c, request)).center(Fill).style(theme::scrim(c))));
        } else if let Some(pin) = &self.pin_prompt {
            layers = layers.push(opaque(container(self.pin_modal(c, pin)).center(Fill).style(theme::scrim(c))));
        }
        layers.into()
    }

    // ----- main ----------------------------------------------------------

    fn subtitle(&self) -> String {
        if self.starting {
            return "Starting...".into();
        }
        if self.engine_error.is_some() {
            return "Not receiving".into();
        }
        let addr = match self.addresses.len() {
            0 => format!("port {}", self.port),
            1 => format!("{}:{}", self.addresses[0], self.port),
            _ => format!("{} (+{} more)  port {}", self.addresses[0], self.addresses.len() - 1, self.port),
        };
        format!("Visible to nearby devices  -  {addr}")
    }

    fn main_view(&self, c: Colors) -> Element<'_, Msg> {
        let header = row![
            column![text(self.cfg.alias.clone()).size(26), label(self.subtitle(), 13.0, c.muted)].spacing(3).width(Fill),
            button(icon(Icon::Refresh, 20.0, c.muted)).padding(9).style(theme::button_style(c, Kind::Ghost)).on_press(Msg::Rescan),
            button(icon(Icon::Gear, 20.0, c.muted)).padding(9).style(theme::button_style(c, Kind::Ghost)).on_press(Msg::OpenSettings),
        ]
        .spacing(4)
        .align_y(iced::Center);

        let mut page = column![header].spacing(18);
        if let Some(error) = &self.engine_error {
            page = page.push(
                container(
                    row![
                        column![
                            text("LocalSend could not start").size(16),
                            label(error.clone(), 13.0, c.muted),
                            label("Another copy may already be running, or the port is in use. Change the port in Settings.", 13.0, c.muted),
                        ]
                        .spacing(4)
                        .width(Fill),
                        btn(c, Kind::Secondary, text("Try again").size(14), Some(Msg::RetryStart)),
                    ]
                    .spacing(12)
                    .align_y(iced::Center),
                )
                .padding(16)
                .style(theme::card(c)),
            );
        }

        let mode_switch = row![
            btn(c, if self.mode == Mode::Send { Kind::Secondary } else { Kind::Ghost }, text("Send").size(14), Some(Msg::SwitchMode(Mode::Send))),
            btn(c, if self.mode == Mode::Receive { Kind::Secondary } else { Kind::Ghost }, text("Receive").size(14), Some(Msg::SwitchMode(Mode::Receive))),
        ]
        .spacing(6);

        let content: Element<Msg> = match self.mode {
            Mode::Send => self.send_section(c),
            Mode::Receive => self.receive_section(c),
        };
        page = page.push(mode_switch).push(content);

        if !self.items.is_empty() {
            page = page.push(self.activity(c));
        }
        if let Some(notice) = &self.notice {
            page = page.push(
                container(
                    row![
                        label(notice.clone(), 14.0, c.text).width(Fill),
                        button(icon(Icon::Cross, 14.0, c.muted)).padding(4).style(theme::button_style(c, Kind::Ghost)).on_press(Msg::DismissNotice),
                    ]
                    .align_y(iced::Center),
                )
                .padding([8, 14])
                .style(theme::chip(c)),
            );
        }
        scrollable(container(page).padding(24).width(Fill)).height(Fill).into()
    }

    fn send_section(&self, c: Colors) -> Element<'_, Msg> {
        let actions = row![
            btn(c, Kind::Secondary, icon_label(Icon::File, "Files and folders", c.accent), Some(Msg::PickItems)),
            btn(c, Kind::Secondary, icon_label(Icon::Text, "Text", c.accent), Some(Msg::OpenText)),
            btn(c, Kind::Secondary, icon_label(Icon::Plus, "Paste", c.accent), Some(Msg::PasteClipboard)),
        ]
        .spacing(8)
        .wrap()
        .vertical_spacing(8);

        let mut col = column![actions].spacing(14);
        if self.has_staged() {
            let (what, sub) = match (&self.staged_text, self.staged.len()) {
                (Some(t), _) => (format!("Text, {} characters", t.chars().count()), t.lines().next().unwrap_or("").chars().take(60).collect::<String>()),
                (None, 1) => (
                    self.staged[0].file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    self.staged[0].parent().map(|p| p.display().to_string()).unwrap_or_default(),
                ),
                (None, n) => (format!("{n} items"), String::new()),
            };
            col = col.push(
                container(
                    row![
                        icon(Icon::Check, 18.0, c.accent),
                        column![text(what).size(15), label(if sub.is_empty() { "Choose a device below to send it".to_string() } else { sub }, 12.0, c.muted)]
                            .spacing(2)
                            .width(Fill),
                        btn(c, Kind::Ghost, text("Clear").size(14), Some(Msg::ClearStaged)),
                    ]
                    .spacing(12)
                    .align_y(iced::Center),
                )
                .padding([10, 14])
                .style(theme::chip(c)),
            );
        }

        let devices = self.sorted_devices();
        if devices.is_empty() {
            col = col.push(
                container(
                    column![
                        text(if self.engine.is_some() || self.starting { "Looking for devices..." } else { "No devices" }).size(18),
                        label(
                            "Open LocalSend on the other device and join the same network. If nothing shows up, allow port 53317 (TCP and UDP) in the firewall, or add the device by its IP address.",
                            13.0,
                            c.muted
                        ),
                    ]
                    .spacing(6),
                )
                .padding(22)
                .width(Fill)
                .style(theme::card(c)),
            );
        } else {
            col = col.push(
                row(devices.into_iter().enumerate().map(|(i, d)| self.device_card(c, i, d))).spacing(12).wrap().vertical_spacing(12),
            );
        }

        // Add by IP
        let add: Element<Msg> = match &self.add_ip {
            None => row![btn(c, Kind::Ghost, text("Add by IP address").size(14), Some(Msg::AddIpOpen))].into(),
            Some(value) => row![
                text_input("192.168.1.20 or 192.168.1.20:53317", value)
                    .id(ADD_IP_ID)
                    .on_input(Msg::AddIpInput)
                    .on_submit(Msg::AddIpSubmit)
                    .padding(9)
                    .size(14)
                    .width(Length::Fixed(300.0)),
                btn(c, Kind::Primary, text(if self.add_ip_busy { "Looking..." } else { "Add" }).size(14), (!self.add_ip_busy).then_some(Msg::AddIpSubmit)),
            ]
            .spacing(8)
            .align_y(iced::Center)
            .into(),
        };
        col.push(add).into()
    }

    fn device_card(&self, c: Colors, index: usize, d: &Device) -> Element<'_, Msg> {
        let sub = match &d.model {
            Some(m) if !m.is_empty() => format!("{} - {}", kind_name(d.kind), m),
            _ => kind_name(d.kind).to_string(),
        };
        let shortcut: Element<Msg> = if index < 9 { label((index + 1).to_string(), 12.0, c.muted).into() } else { Space::new().into() };
        let content = column![
            row![icon(device_icon(d.kind), 30.0, c.accent), Space::new().width(Fill), shortcut].align_y(iced::Top),
            Space::new().height(10),
            text(d.alias.clone()).size(17),
            label(sub, 12.0, c.muted),
            label(d.host.clone(), 12.0, c.muted),
        ]
        .spacing(2);
        button(content)
            .width(Length::Fixed(CARD_W))
            .padding(16)
            .style(theme::card_button(c))
            .on_press(Msg::DeviceClicked(d.fingerprint.clone()))
            .into()
    }

    fn receive_section(&self, c: Colors) -> Element<'_, Msg> {
        let addr = if self.addresses.is_empty() {
            format!("port {}", self.port)
        } else {
            self.addresses.iter().map(|a| format!("{a}:{}", self.port)).collect::<Vec<_>>().join("   ")
        };
        container(
            column![
                icon(Icon::ArrowDown, 34.0, c.accent),
                text(if self.engine_error.is_none() && !self.starting { "Ready to receive" } else { "Not receiving" }).size(22),
                label(format!("Other devices see this one as {}", self.cfg.alias), 14.0, c.muted),
                label(addr, 13.0, c.muted),
                Space::new().height(6),
                label(format!("Files are saved to {}", self.cfg.download_dir.display()), 13.0, c.muted),
                btn(c, Kind::Secondary, text("Open the folder").size(14), Some(Msg::OpenFolder)),
            ]
            .spacing(6)
            .align_x(iced::Center),
        )
        .padding(30)
        .center_x(Fill)
        .style(theme::card(c))
        .into()
    }

    // ----- activity --------------------------------------------------------

    fn activity(&self, c: Colors) -> Element<'_, Msg> {
        let any_final = self.items.iter().any(|i| match i {
            Item::Transfer(t) => t.state.is_final(),
            Item::Message { .. } => true,
        });
        let mut col = column![row![
            label("Activity", 14.0, c.muted).width(Fill),
            if any_final { btn(c, Kind::Ghost, text("Clear").size(13), Some(Msg::ClearFinished)).padding([4, 10]) } else { btn(c, Kind::Ghost, text("").size(13), None).padding(0) },
        ]
        .align_y(iced::Center)]
        .spacing(8);
        for item in &self.items {
            col = col.push(match item {
                Item::Transfer(t) => self.transfer_row(c, t),
                Item::Message { key, alias, text: body } => self.message_row(c, *key, alias, body),
            });
        }
        col.into()
    }

    fn transfer_row(&self, c: Colors, t: &Transfer) -> Element<'_, Msg> {
        let up = t.info.direction == Direction::Send;
        let id = t.info.id;
        let (status, color) = match &t.state {
            TransferState::Waiting if t.detail.is_empty() => ("Waiting...".to_string(), c.muted),
            TransferState::Waiting => (t.detail.clone(), c.muted),
            TransferState::Active => {
                let pct = if t.info.bytes > 0 { (t.done as f64 / t.info.bytes as f64 * 100.0) as u32 } else { 0 };
                (format!("{} of {}  -  {pct}%", format_bytes(t.done), format_bytes(t.info.bytes)), c.muted)
            }
            TransferState::Done if t.detail.is_empty() => ("Done".to_string(), c.success),
            TransferState::Done => (t.detail.clone(), c.success),
            TransferState::Failed(e) => (e.clone(), c.danger),
            TransferState::Cancelled => ("Cancelled".to_string(), c.muted),
            TransferState::Declined => ("Declined".to_string(), c.muted),
            TransferState::PinRequired { .. } => ("Needs a PIN".to_string(), c.muted),
        };
        let who = if up { format!("To {}", t.info.peer) } else { format!("From {}", t.info.peer) };
        let action: Element<Msg> = if t.state.is_final() {
            let mut r = row![].spacing(4);
            if !up && t.state == TransferState::Done {
                r = r.push(btn(c, Kind::Ghost, text("Open folder").size(13), Some(Msg::OpenFolder)).padding([4, 10]));
            }
            r.push(
                button(icon(Icon::Cross, 14.0, c.muted)).padding(6).style(theme::button_style(c, Kind::Ghost)).on_press(Msg::Dismiss(id)),
            )
            .into()
        } else {
            btn(c, Kind::Danger, text("Cancel").size(13), Some(Msg::CancelTransfer(id))).padding([4, 10]).into()
        };
        let mut body = column![
            row![
                icon(if up { Icon::ArrowUp } else { Icon::ArrowDown }, 18.0, c.accent),
                column![text(t.info.title.clone()).size(15), label(who, 12.0, c.muted)].spacing(1).width(Fill),
                action,
            ]
            .spacing(12)
            .align_y(iced::Center),
        ]
        .spacing(8);
        if matches!(t.state, TransferState::Active) && t.info.bytes > 0 {
            body = body.push(
                progress_bar(0.0..=t.info.bytes as f32, t.done as f32).girth(5).style(move |_| progress_bar::Style {
                    background: iced::Background::Color(c.border),
                    bar: iced::Background::Color(c.accent),
                    border: iced::border::rounded(3),
                }),
            );
        }
        body = body.push(label(status, 12.0, color));
        container(body).padding([12, 14]).width(Fill).style(theme::card(c)).into()
    }

    fn message_row(&self, c: Colors, key: u64, alias: &str, body: &str) -> Element<'_, Msg> {
        container(
            column![
                row![
                    icon(Icon::Text, 18.0, c.accent),
                    label(format!("Message from {alias}"), 12.0, c.muted).width(Fill),
                    btn(c, Kind::Ghost, text("Copy").size(13), Some(Msg::Copy(body.to_string()))).padding([4, 10]),
                    button(icon(Icon::Cross, 14.0, c.muted)).padding(6).style(theme::button_style(c, Kind::Ghost)).on_press(Msg::Dismiss(key)),
                ]
                .spacing(10)
                .align_y(iced::Center),
                text(body.to_string()).size(15),
            ]
            .spacing(8),
        )
        .padding([12, 14])
        .width(Fill)
        .style(theme::card(c))
        .into()
    }

    // ----- modals -----------------------------------------------------------

    fn request_modal(&self, c: Colors, r: &IncomingRequest) -> Element<'_, Msg> {
        let mut files = column![].spacing(4);
        for (name, size) in r.files.iter().take(7) {
            files = files.push(
                row![label(name.clone(), 14.0, c.text).width(Fill), label(format_bytes(*size), 12.0, c.muted)].spacing(10),
            );
        }
        if r.files.len() > 7 {
            files = files.push(label(format!("and {} more", r.files.len() - 7), 13.0, c.muted));
        }
        let more = self.incoming.len().saturating_sub(1);
        let mut col = column![
            row![icon(Icon::ArrowDown, 22.0, c.accent), text(r.alias.clone()).size(20)].spacing(10).align_y(iced::Center),
            label(
                format!(
                    "wants to send you {} file{} ({})",
                    r.files.len(),
                    if r.files.len() == 1 { "" } else { "s" },
                    format_bytes(r.bytes)
                ),
                14.0,
                c.muted
            ),
            container(files).padding(12).width(Fill).style(theme::card(c)),
        ]
        .spacing(12);
        if r.verified {
            col = col.push(checkbox(self.trust_next).label("Always accept from this device").on_toggle(Msg::TrustToggle).size(18).text_size(14));
        } else {
            col = col.push(label("This sender could not be verified (plain HTTP).", 12.0, c.muted));
        }
        col = col.push(
            row![
                label(if more > 0 { format!("{more} more waiting") } else { String::new() }, 12.0, c.muted).width(Fill),
                btn(c, Kind::Secondary, text("Decline").size(15), Some(Msg::Answer(r.id.clone(), Answer::Decline))),
                btn(
                    c,
                    Kind::Primary,
                    text("Accept").size(15),
                    Some(Msg::Answer(r.id.clone(), if self.trust_next { Answer::AcceptAndTrust } else { Answer::Accept }))
                ),
            ]
            .spacing(10)
            .align_y(iced::Center),
        );
        container(col).padding(22).width(Length::Fixed(440.0)).style(theme::card(c)).into()
    }

    fn pin_modal(&self, c: Colors, p: &super::PinPrompt) -> Element<'_, Msg> {
        let mut col = column![
            text(format!("{} asks for a PIN", p.peer)).size(20),
            label("Enter the PIN shown on the other device.", 14.0, c.muted),
            text_input("PIN", &p.input).id(PIN_ID).secure(true).on_input(Msg::PinInput).on_submit(Msg::PinSubmit).padding(10).size(16),
        ]
        .spacing(12);
        if p.wrong {
            col = col.push(label("That PIN was not accepted.", 13.0, c.danger));
        }
        col = col.push(
            row![
                Space::new().width(Fill),
                btn(c, Kind::Secondary, text("Cancel").size(15), Some(Msg::PinCancel)),
                btn(c, Kind::Primary, text("Send").size(15), Some(Msg::PinSubmit)),
            ]
            .spacing(10),
        );
        container(col).padding(22).width(Length::Fixed(380.0)).style(theme::card(c)).into()
    }

    // ----- text ---------------------------------------------------------------

    pub(super) fn text_view(&self, c: Colors) -> Element<'_, Msg> {
        container(
            column![
                text("Send text").size(22),
                label("Write or paste a message. Then pick a device.", 13.0, c.muted),
                container(text_editor(&self.text).on_action(Msg::TextEdit).padding(12).size(15).height(Fill)).style(theme::card(c)).height(Fill),
                row![
                    Space::new().width(Fill),
                    btn(c, Kind::Ghost, text("Cancel").size(15), Some(Msg::TextCancel)),
                    btn(c, Kind::Primary, text("Use this text").size(15), Some(Msg::TextUse)),
                ]
                .spacing(10),
            ]
            .spacing(12),
        )
        .padding(24)
        .into()
    }

    // ----- settings ------------------------------------------------------------

    fn settings_view(&self, c: Colors) -> Element<'_, Msg> {
        fn field<'a>(c: Colors, title: &'static str, hint: &'static str, input: Element<'a, Msg>) -> Element<'a, Msg> {
            column![text(title).size(15), input, label(hint, 12.0, c.muted)].spacing(5).into()
        }
        let input = |ph: &'static str, v: &str, f: fn(String) -> Msg| -> Element<'_, Msg> {
            text_input(ph, v).on_input(f).padding(9).size(15).into()
        };
        let d = &self.draft;
        let mut trusted = column![].spacing(6);
        if d.trusted.is_empty() {
            trusted = trusted.push(label("No trusted devices. Tick \"Always accept\" in a request to add one.", 12.0, c.muted));
        }
        for t in &d.trusted {
            trusted = trusted.push(
                row![
                    text(t.alias.clone()).size(14).width(Fill),
                    btn(c, Kind::Ghost, text("Remove").size(13), Some(Msg::RemoveTrusted(t.fingerprint.clone()))).padding([4, 10]),
                ]
                .align_y(iced::Center),
            );
        }
        let theme_pick = pick_list(&ThemeChoice::ALL[..], Some(d.theme), Msg::ThemePick).padding(8).text_size(15);

        let form = column![
            field(c, "Device name", "How other devices see this one.", input("Name", &d.alias, Msg::AliasInput)),
            field(
                c,
                "Save received files to",
                "",
                row![
                    container(text(d.download_dir.display().to_string()).size(14)).padding([9, 12]).width(Fill).style(theme::card(c)),
                    btn(c, Kind::Secondary, text("Choose...").size(14), Some(Msg::PickDownload)),
                ]
                .spacing(8)
                .align_y(iced::Center)
                .into()
            ),
            field(c, "Port", "Default 53317. Other LocalSend apps look here, so change it only if it is taken.", input("53317", &self.port_text, Msg::PortInput)),
            field(c, "PIN", "Optional. Senders must enter it before they can send here.", input("No PIN", &d.pin, Msg::PinSetting)),
            checkbox(d.https).label("Encrypt transfers (HTTPS)").on_toggle(Msg::HttpsToggle).size(18).text_size(15),
            label("Leave this on. Plain HTTP is only for very old devices, and trusted devices cannot be verified over it.", 12.0, c.muted),
            checkbox(d.auto_accept_trusted).label("Accept from trusted devices without asking").on_toggle(Msg::AutoAcceptToggle).size(18).text_size(15),
            trusted,
            field(c, "Theme", "System follows the desktop when it says so; otherwise dark.", theme_pick.into()),
            label(format!("This device's fingerprint: {}", short_fp(self.identity.fingerprint.as_str())), 12.0, c.muted),
        ]
        .spacing(16);

        let form = if super::SUPPORT_ENABLED {
            form.push(btn(c, Kind::Secondary, text("Support the project").size(14), Some(Msg::OpenSupport)))
        } else {
            form
        };

        let mut page = column![
            row![text("Settings").size(24).width(Fill)].align_y(iced::Center),
            scrollable(container(form).padding([0, 4])).height(Fill),
        ]
        .spacing(16);
        if let Some(notice) = &self.notice {
            page = page.push(label(notice.clone(), 13.0, c.danger));
        }
        page = page.push(
            row![
                Space::new().width(Fill),
                btn(c, Kind::Ghost, text("Cancel").size(15), Some(Msg::CloseSettings)),
                btn(c, Kind::Primary, text("Save").size(15), Some(Msg::SaveSettings)),
            ]
            .spacing(10),
        );
        container(page).padding(24).into()
    }
}

fn short_fp(fp: &str) -> String {
    fp.chars().take(16).collect::<String>() + "..."
}

impl ThemeChoice {
    pub const ALL: [ThemeChoice; 3] = [ThemeChoice::System, ThemeChoice::Dark, ThemeChoice::Light];
}

impl std::fmt::Display for ThemeChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            ThemeChoice::System => "System",
            ThemeChoice::Dark => "Dark",
            ThemeChoice::Light => "Light",
        })
    }
}
