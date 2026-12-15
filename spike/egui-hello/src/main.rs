use eframe::egui;

const DEVICES: &[(&str, &str)] = &[
    ("Cute Tomato", "Phone, 192.168.1.20"),
    ("Wise Cherry", "Laptop, 192.168.1.31"),
    ("Brave Plum", "Desktop, 192.168.1.40"),
];

struct App {
    sent: u32,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.heading("Nearby");
        for (name, sub) in DEVICES {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(*name).size(18.0));
                        ui.small(*sub);
                    });
                    if ui.button("Send").clicked() {
                        self.sent += 1;
                    }
                });
            });
        }
        ui.label(format!("sent {}", self.sent));
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions::default();
    eframe::run_native("egui hello", options, Box::new(|_| Ok(Box::new(App { sent: 0 }))))
}
