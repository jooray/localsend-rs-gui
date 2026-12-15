use iced::widget::{button, column, container, row, scrollable, text};
use iced::{window, Element, Fill, Task, Theme};

#[derive(Default)]
struct State {
    sent: u32,
}

#[derive(Debug, Clone)]
enum Msg {
    Send(usize),
    Snap,
    Shot(window::Screenshot),
}

const DEVICES: &[(&str, &str)] = &[
    ("Cute Tomato", "Phone, 192.168.1.20"),
    ("Wise Cherry", "Laptop, 192.168.1.31"),
    ("Brave Plum", "Desktop, 192.168.1.40"),
];

fn update(state: &mut State, msg: Msg) -> Task<Msg> {
    match msg {
        Msg::Send(i) => { state.sent += i as u32 + 1; Task::none() }
        Msg::Snap => window::latest().and_then(window::screenshot).map(Msg::Shot),
        Msg::Shot(s) => {
            let path = std::env::var("SHOT").unwrap();
            let file = std::fs::File::create(path).unwrap();
            let mut enc = png::Encoder::new(file, s.size.width, s.size.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&s.rgba).unwrap();
            std::process::exit(0)
        }
    }
}

fn boot() -> (State, Task<Msg>) {
    let t = if std::env::var("SHOT").is_ok() {
        Task::perform(async { std::thread::sleep(std::time::Duration::from_millis(1500)); }, |_| Msg::Snap)
    } else { Task::none() };
    (State::default(), t)
}

fn view(state: &State) -> Element<'_, Msg> {
    let mut list = column![].spacing(12);
    for (i, (name, sub)) in DEVICES.iter().enumerate() {
        list = list.push(
            container(
                row![
                    column![text(*name).size(18), text(*sub).size(13)].spacing(4).width(Fill),
                    button("Send").on_press(Msg::Send(i)),
                ]
                .align_y(iced::Center),
            )
            .padding(16)
            .style(container::rounded_box),
        );
    }
    container(column![text("Nearby").size(28), scrollable(list), text(format!("sent {}", state.sent))].spacing(16))
        .padding(24)
        .into()
}

fn main() -> iced::Result {
    iced::application(boot, update, view)
        .title("iced hello")
        .theme(|_: &State| Theme::Dark)
        .window_size((480.0, 560.0))
        .run()
}
