#![windows_subsystem = "windows"]
//! AutoOff: matikan PC (atau sleep/hibernate/restart/kunci) setelah download selesai,
//! dari sumber apa pun. Download dideteksi dari kecepatan jaringan.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Layout, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Vec2, pos2, vec2,
};
use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetSuspendState, SetThreadExecutionState,
};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, GetCurrentProcess, INFINITE, SetEvent, WaitForSingleObject,
};
use windows::core::w;

mod icon;
use icon::make_icon;

// ---------- Warna ----------
const BG: Color32 = Color32::from_rgb(0x0E, 0x10, 0x16);
const CARD: Color32 = Color32::from_rgb(0x16, 0x1A, 0x23);
const CARD2: Color32 = Color32::from_rgb(0x1F, 0x24, 0x31);
const STROKE: Color32 = Color32::from_rgb(0x2A, 0x30, 0x3F);
const TEXT: Color32 = Color32::from_rgb(0xE8, 0xEC, 0xF4);
const MUTED: Color32 = Color32::from_rgb(0x8A, 0x93, 0xA6);
const ACCENT: Color32 = Color32::from_rgb(0x7C, 0x6C, 0xFF);
const ACCENT2: Color32 = Color32::from_rgb(0x22, 0xD3, 0xEE);
const GOOD: Color32 = Color32::from_rgb(0x34, 0xD3, 0x99);
const WARN: Color32 = Color32::from_rgb(0xFB, 0xBF, 0x24);
const BAD: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);

static QUIT: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(true);

const ACTIONS: [&str; 5] = ["Matikan", "Sleep", "Hibernate", "Restart", "Kunci"];
const ACTION_NOUN: [&str; 5] = ["mati", "sleep", "hibernate", "restart", "terkunci"];
const HIST: usize = 120;

// ---------- Pengaturan ----------
#[derive(Clone)]
struct Settings {
    action: usize,
    threshold_kb: f32,
    quiet_min: f32,
    countdown_s: f32,
    force: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { action: 0, threshold_kb: 200.0, quiet_min: 5.0, countdown_s: 60.0, force: true }
    }
}

fn settings_path() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("APPDATA")?).join("AutoOff");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("settings.txt"))
}

impl Settings {
    fn load() -> Self {
        let mut s = Self::default();
        let Some(text) = settings_path().and_then(|p| std::fs::read_to_string(p).ok()) else {
            return s;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            match k.trim() {
                "action" => s.action = v.trim().parse::<usize>().unwrap_or(0).min(ACTIONS.len() - 1),
                "threshold_kb" => s.threshold_kb = v.trim().parse().unwrap_or(s.threshold_kb).clamp(20.0, 5000.0),
                "quiet_min" => s.quiet_min = v.trim().parse().unwrap_or(s.quiet_min).clamp(1.0, 30.0),
                "countdown_s" => s.countdown_s = v.trim().parse().unwrap_or(s.countdown_s).clamp(10.0, 120.0),
                "force" => s.force = v.trim() == "1",
                _ => {}
            }
        }
        s
    }

    fn save(&self) {
        if let Some(p) = settings_path() {
            let _ = std::fs::write(
                p,
                format!(
                    "action={}\nthreshold_kb={}\nquiet_min={}\ncountdown_s={}\nforce={}\n",
                    self.action, self.threshold_kb, self.quiet_min, self.countdown_s, self.force as u8
                ),
            );
        }
    }
}

// ---------- Jaringan ----------
/// Total byte yang diterima semua adapter fisik yang aktif (tanpa loopback/virtual, supaya tidak dobel).
fn rx_bytes() -> u64 {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return 0;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let mut total = 0u64;
        for r in rows {
            let hardware = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
            if hardware && r.OperStatus == IfOperStatusUp && r.Type != 24 {
                total = total.saturating_add(r.InOctets);
            }
        }
        FreeMibTable(table as *const _);
        total
    }
}

// ---------- Aksi daya ----------
fn run_action(action: usize, force: bool) {
    let hidden = |c: &mut Command| {
        c.creation_flags(0x0800_0000);
    };
    match action {
        0 | 2 | 3 => {
            let mut c = Command::new("shutdown.exe");
            match action {
                0 => c.args(["/s", "/t", "0"]),
                2 => c.arg("/h"),
                _ => c.args(["/r", "/t", "0"]),
            };
            if force && action != 2 {
                c.arg("/f");
            }
            hidden(&mut c);
            let _ = c.spawn();
        }
        1 => unsafe {
            let _ = SetSuspendState(0, 0, 0);
        },
        _ => unsafe {
            let _ = LockWorkStation();
        },
    }
}

fn keep_awake(on: bool) {
    unsafe {
        SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS });
    }
}

fn trim_memory() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

// ---------- Logika ----------
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Idle,
    Waiting,
    Downloading,
    Settling,
    Countdown,
    Done,
}

struct App {
    s: Settings,
    phase: Phase,
    samples: VecDeque<f32>,
    last_total: Option<u64>,
    last_tick: Instant,
    up_secs: u32,
    quiet_secs: u32,
    countdown_left: u32,
    session_bytes: f64,
    ticks: u64,
    _tray: Option<tray_icon::TrayIcon>,
}

impl App {
    fn avg10(&self) -> f32 {
        let n = self.samples.len().min(10);
        if n == 0 {
            return 0.0;
        }
        self.samples.iter().rev().take(n).sum::<f32>() / n as f32
    }

    fn threshold(&self) -> f32 {
        self.s.threshold_kb * 1024.0
    }

    fn monitoring(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Done)
    }

    fn start(&mut self) {
        self.s.save();
        self.phase = Phase::Waiting;
        self.up_secs = 0;
        self.quiet_secs = 0;
        self.session_bytes = 0.0;
        keep_awake(true);
    }

    fn stop(&mut self) {
        self.phase = Phase::Idle;
        keep_awake(false);
    }

    fn tick(&mut self) {
        let total = rx_bytes();
        let dt = self.last_tick.elapsed().as_secs_f32().max(0.2);
        self.last_tick = Instant::now();
        let rate = match self.last_total {
            Some(prev) => total.saturating_sub(prev) as f32 / dt,
            None => 0.0,
        };
        self.last_total = Some(total);
        if self.samples.len() >= HIST {
            self.samples.pop_front();
        }
        self.samples.push_back(rate);
        self.ticks += 1;

        let thr = self.threshold();
        let avg = self.avg10();
        if matches!(self.phase, Phase::Waiting | Phase::Downloading | Phase::Settling) {
            self.session_bytes += (rate * dt) as f64;
        }
        match self.phase {
            Phase::Waiting => {
                self.up_secs = if avg >= thr { self.up_secs + 1 } else { 0 };
                if self.up_secs >= 10 {
                    self.phase = Phase::Downloading;
                    self.quiet_secs = 0;
                }
            }
            Phase::Downloading => {
                if avg < thr {
                    self.phase = Phase::Settling;
                    self.quiet_secs = 1;
                }
            }
            Phase::Settling => {
                if avg >= thr {
                    self.phase = Phase::Downloading;
                    self.quiet_secs = 0;
                } else {
                    self.quiet_secs += 1;
                    if self.quiet_secs as f32 >= self.s.quiet_min * 60.0 {
                        self.phase = Phase::Countdown;
                        self.countdown_left = self.s.countdown_s as u32;
                    }
                }
            }
            Phase::Countdown => {
                self.countdown_left = self.countdown_left.saturating_sub(1);
                if self.countdown_left == 0 {
                    self.finish();
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self) {
        self.phase = Phase::Done;
        if self.s.action == 1 {
            keep_awake(false);
        }
        run_action(self.s.action, self.s.force);
        keep_awake(false);
    }
}

// ---------- Format ----------
fn fmt_speed(bps: f32) -> (String, &'static str) {
    if bps >= 1024.0 * 1024.0 {
        let v = bps / 1048576.0;
        (if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") }, "MB/s")
    } else {
        let v = bps / 1024.0;
        (if v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") }, "KB/s")
    }
}

fn fmt_kb(kb: f64) -> String {
    if kb >= 1024.0 { format!("{:.1} MB/s", kb / 1024.0) } else { format!("{kb:.0} KB/s") }
}

fn fmt_bytes(b: f64) -> String {
    if b >= 1073741824.0 {
        format!("{:.2} GB", b / 1073741824.0)
    } else if b >= 1048576.0 {
        format!("{:.1} MB", b / 1048576.0)
    } else {
        format!("{:.0} KB", b / 1024.0)
    }
}

fn mmss(secs: u32) -> String {
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

// ---------- Widget kecil ----------
fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, STROKE))
        .corner_radius(16)
        .inner_margin(14)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn muted(t: &str) -> RichText {
    RichText::new(t).size(12.5).color(MUTED)
}

fn segmented(ui: &mut egui::Ui, labels: &[&str], sel: &mut usize) {
    let n = labels.len() as f32;
    let gap = 6.0;
    let w = ((ui.available_width() - gap * (n - 1.0)) / n).floor();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (i, l) in labels.iter().enumerate() {
            let on = *sel == i;
            let b = egui::Button::new(RichText::new(*l).size(13.0).color(if on { Color32::WHITE } else { TEXT }))
                .fill(if on { ACCENT } else { CARD2 })
                .stroke(Stroke::new(1.0, if on { ACCENT } else { STROKE }))
                .corner_radius(10)
                .min_size(vec2(w, 34.0));
            if ui.add(b).clicked() {
                *sel = i;
            }
        }
    });
}

fn toggle(ui: &mut egui::Ui, on: &mut bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let bg = CARD2.lerp_to_gamma(ACCENT, t);
    let p = ui.painter();
    p.rect_filled(rect, 12, bg);
    p.rect_stroke(rect, 12, Stroke::new(1.0, STROKE), StrokeKind::Inside);
    let x = rect.left() + 12.0 + (rect.width() - 24.0) * t;
    p.circle_filled(pos2(x, rect.center().y), 8.5, Color32::WHITE);
}

fn setting_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_sized([112.0, 24.0], egui::Label::new(muted(label)));
        add(ui);
    });
}

fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(12.5), color);
    let size = vec2(galley.size().x + 32.0, 26.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 13, color.gamma_multiply(0.16));
    p.circle_filled(pos2(rect.left() + 13.0, rect.center().y), 3.5, color);
    p.galley(pos2(rect.left() + 23.0, rect.center().y - galley.size().y / 2.0), galley, color);
}

fn big_button(ui: &mut egui::Ui, text: &str, fill: Color32, w: f32) -> bool {
    ui.add_sized(
        [w, 50.0],
        egui::Button::new(RichText::new(text).size(16.0).strong().color(Color32::WHITE))
            .fill(fill)
            .corner_radius(14),
    )
    .clicked()
}

fn ring(painter: &egui::Painter, center: Pos2, radius: f32, frac: f32, color: Color32) {
    painter.circle_stroke(center, radius, Stroke::new(5.0, CARD2));
    let n = 64;
    let steps = ((n as f32) * frac.clamp(0.0, 1.0)).ceil() as usize;
    if steps == 0 {
        return;
    }
    let pts: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac.clamp(0.0, 1.0) * (i as f32 / steps as f32);
            center + vec2(a.cos(), a.sin()) * radius
        })
        .collect();
    painter.add(Shape::line(pts, Stroke::new(5.0, color)));
}

fn sparkline(ui: &mut egui::Ui, samples: &VecDeque<f32>, threshold: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 10, CARD2.gamma_multiply(0.55));
    let peak = samples.iter().cloned().fold(0.0f32, f32::max).max(threshold * 2.0).max(256.0 * 1024.0);
    let step = rect.width() / (HIST as f32 - 1.0);
    let off = HIST - samples.len();
    let pts: Vec<Pos2> = samples
        .iter()
        .enumerate()
        .map(|(i, v)| pos2(rect.left() + (i + off) as f32 * step, rect.bottom() - 4.0 - (v / peak).min(1.0) * (height - 12.0)))
        .collect();
    if pts.len() >= 2 {
        let mut mesh = egui::Mesh::default();
        let top = ACCENT2.gamma_multiply(0.35);
        let bot = ACCENT2.gamma_multiply(0.0);
        for pt in &pts {
            mesh.colored_vertex(*pt, top);
            mesh.colored_vertex(pos2(pt.x, rect.bottom()), bot);
        }
        for i in 0..pts.len() as u32 - 1 {
            let a = i * 2;
            mesh.add_triangle(a, a + 1, a + 2);
            mesh.add_triangle(a + 1, a + 3, a + 2);
        }
        p.add(Shape::mesh(mesh));
        p.add(Shape::line(pts, Stroke::new(2.0, ACCENT2)));
    }
    let ty = rect.bottom() - 4.0 - (threshold / peak).min(1.0) * (height - 12.0);
    p.add(Shape::dashed_line(
        &[pos2(rect.left() + 6.0, ty), pos2(rect.right() - 6.0, ty)],
        Stroke::new(1.0, WARN.gamma_multiply(0.7)),
        5.0,
        4.0,
    ));
    p.text(pos2(rect.right() - 8.0, ty - 2.0), Align2::RIGHT_BOTTOM, "batas", FontId::proportional(10.5), WARN.gamma_multiply(0.85));
}

// ---------- UI ----------
impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) && !QUIT.load(Ordering::Relaxed) && self.monitoring() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            SHOWN.store(false, Ordering::Relaxed);
            trim_memory();
        }
        if self.last_tick.elapsed() >= Duration::from_millis(950) {
            self.tick();
            if let Some(t) = &self._tray {
                if self.ticks % 5 == 0 || self.phase == Phase::Countdown {
                    let _ = t.set_tooltip(Some(self.tooltip()));
                }
            }
            // Kembalikan memori yang tidak terpakai ke Windows (GPU driver memakan banyak)
            if self.ticks % if SHOWN.load(Ordering::Relaxed) { 30 } else { 60 } == 0 {
                trim_memory();
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Frame::new().fill(BG).inner_margin(18).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
            self.header(ui);
            self.hero(ui);
            self.status(ui);
            self.settings_card(ui);
            self.main_button(ui);
        });
        let _ = ctx;
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.s.save();
        keep_awake(false);
    }
}

impl App {
    fn tooltip(&self) -> String {
        match self.phase {
            Phase::Idle => "AutoOff: tidak aktif".into(),
            Phase::Waiting => "AutoOff: menunggu download".into(),
            Phase::Downloading => format!("AutoOff: mengunduh ({} {})", fmt_speed(self.avg10()).0, fmt_speed(self.avg10()).1),
            Phase::Settling => format!("AutoOff: sepi {} / {}", mmss(self.quiet_secs), mmss((self.s.quiet_min * 60.0) as u32)),
            Phase::Countdown => format!("AutoOff: PC {} dalam {} dtk", ACTION_NOUN[self.s.action], self.countdown_left),
            Phase::Done => "AutoOff: selesai".into(),
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
            let tex = ui.ctx().load_texture(
                "logo",
                egui::ColorImage::from_rgba_unmultiplied([64, 64], &make_icon(64)),
                egui::TextureOptions::LINEAR,
            );
            ui.painter().image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("AutoOff").size(21.0).strong().color(TEXT));
                ui.label(muted("Matikan PC setelah download selesai"));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (t, c) = match self.phase {
                    Phase::Idle => ("Siap", MUTED),
                    Phase::Waiting => ("Menunggu", WARN),
                    Phase::Downloading => ("Mengunduh", ACCENT2),
                    Phase::Settling => ("Hampir selesai", GOOD),
                    Phase::Countdown => ("Hitung mundur", BAD),
                    Phase::Done => ("Selesai", GOOD),
                };
                chip(ui, t, c);
            });
        });
    }

    fn hero(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            let cur = self.samples.back().copied().unwrap_or(0.0);
            let (v, unit) = fmt_speed(cur);
            ui.horizontal(|ui| {
                ui.label(RichText::new(v).size(40.0).strong().color(TEXT));
                ui.label(RichText::new(unit).size(16.0).color(MUTED));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.with_layout(Layout::top_down(Align::Max), |ui| {
                            ui.label(muted("Terunduh sesi ini"));
                            ui.label(RichText::new(fmt_bytes(self.session_bytes)).size(15.0).strong().color(TEXT));
                        });
                    });
                });
            });
            ui.add_space(2.0);
            sparkline(ui, &self.samples, self.threshold(), 78.0);
            ui.label(muted("Kecepatan unduh semua aplikasi, 2 menit terakhir"));
        });
    }

    fn status(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            ui.set_min_height(66.0);
            match self.phase {
                Phase::Countdown => {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(60.0, 60.0), Sense::hover());
                        ring(ui.painter(), rect.center(), 24.0, self.countdown_left as f32 / self.s.countdown_s, BAD);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(format!("PC {} dalam {} detik", ACTION_NOUN[self.s.action], self.countdown_left)).size(16.0).strong().color(TEXT));
                            ui.label(muted("Tekan BATAL kalau belum mau."));
                        });
                    });
                    ui.ctx().request_repaint_after(Duration::from_millis(500));
                }
                Phase::Settling => {
                    let total = (self.s.quiet_min * 60.0) as u32;
                    ui.label(RichText::new("Download sepertinya sudah selesai").size(15.0).strong().color(TEXT));
                    ui.label(muted(&format!("Memastikan jaringan tetap sepi: {} / {}", mmss(self.quiet_secs), mmss(total))));
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                    ui.painter().rect_filled(rect, 4, CARD2);
                    let w = rect.width() * (self.quiet_secs as f32 / total as f32).clamp(0.0, 1.0);
                    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), 4, GOOD);
                }
                Phase::Downloading => {
                    ui.label(RichText::new("Download sedang berjalan").size(15.0).strong().color(TEXT));
                    ui.label(muted(&format!("Begitu kecepatan di bawah {} selama {} menit, PC akan {}.", fmt_kb(self.s.threshold_kb as f64), self.s.quiet_min as u32, ACTION_NOUN[self.s.action])));
                }
                Phase::Waiting => {
                    ui.label(RichText::new("Menunggu download dimulai").size(15.0).strong().color(TEXT));
                    ui.label(muted("Mulai download-nya sekarang. Pemantauan baru aktif setelah ada unduhan."));
                }
                Phase::Done => {
                    ui.label(RichText::new("Perintah sudah dikirim").size(15.0).strong().color(TEXT));
                    ui.label(muted("Kalau PC belum mati, tutup aplikasi ini lalu coba lagi."));
                }
                Phase::Idle => {
                    ui.label(RichText::new("Atur pilihan di bawah, lalu mulai").size(15.0).strong().color(TEXT));
                    ui.label(muted("Cocok untuk Steam, launcher game, browser, atau torrent."));
                }
            }
        });
    }

    fn settings_card(&mut self, ui: &mut egui::Ui) {
        let enabled = !self.monitoring();
        card(ui, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                ui.label(muted("Setelah download selesai"));
                segmented(ui, &ACTIONS, &mut self.s.action);
                ui.spacing_mut().slider_width = 150.0;
                setting_row(ui, "Batas kecepatan", |ui| {
                    ui.add(
                        egui::Slider::new(&mut self.s.threshold_kb, 20.0..=5000.0)
                            .logarithmic(true)
                            .show_value(true)
                            .custom_formatter(|v, _| fmt_kb(v))
                            .custom_parser(|s| s.trim().trim_end_matches("KB/s").trim().parse::<f64>().ok()),
                    );
                });
                setting_row(ui, "Tunggu sepi", |ui| {
                    ui.add(egui::Slider::new(&mut self.s.quiet_min, 1.0..=30.0).integer().suffix(" menit"));
                });
                setting_row(ui, "Hitung mundur", |ui| {
                    ui.add(egui::Slider::new(&mut self.s.countdown_s, 10.0..=120.0).integer().suffix(" detik"));
                });
                if self.s.action == 0 || self.s.action == 3 {
                    setting_row(ui, "Paksa tutup app", |ui| {
                        toggle(ui, &mut self.s.force);
                        ui.label(muted(if self.s.force { "Aktif, tanpa konfirmasi" } else { "Mati, Windows bisa minta konfirmasi" }));
                    });
                }
            });
        });
    }

    fn main_button(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        match self.phase {
            Phase::Idle | Phase::Done => {
                if big_button(ui, "Mulai Pantau", ACCENT, w) {
                    self.start();
                }
            }
            Phase::Countdown => {
                ui.horizontal(|ui| {
                    if big_button(ui, "BATAL", BAD, w * 0.62) {
                        self.stop();
                    }
                    if ui
                        .add_sized([w * 0.38 - 8.0, 50.0], egui::Button::new(RichText::new("Sekarang").size(15.0).color(TEXT)).fill(CARD2).stroke(Stroke::new(1.0, STROKE)).corner_radius(14))
                        .clicked()
                    {
                        self.finish();
                    }
                });
            }
            _ => {
                if ui
                    .add_sized([w, 50.0], egui::Button::new(RichText::new("Hentikan").size(16.0).strong().color(TEXT)).fill(CARD2).stroke(Stroke::new(1.0, STROKE)).corner_radius(14))
                    .clicked()
                {
                    self.stop();
                }
            }
        }
    }
}

// ---------- Main ----------
fn setup_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    let r = CornerRadius::same(10);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.corner_radius = r;
    }
    v.widgets.inactive.bg_fill = CARD2;
    v.widgets.inactive.weak_bg_fill = CARD2;
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x2A, 0x31, 0x44);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2A, 0x31, 0x44);
    v.widgets.active.bg_fill = ACCENT;
    v.widgets.active.weak_bg_fill = ACCENT;
    ctx.set_visuals(v);
}

fn main() -> eframe::Result {
    // Hanya satu instance
    // (instance kedua hanya membangunkan jendela instance pertama lewat event)
    let show_event = unsafe {
        let ev = CreateEventW(None, false, false, w!("Local\\AutoOffShow")).ok();
        let _ = CreateMutexW(None, true, w!("Local\\AutoOffSingleInstance"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some(e) = ev {
                let _ = SetEvent(e);
            }
            return Ok(());
        }
        ev.map(|e| e.0 as usize)
    };
    let icon = egui::IconData { rgba: make_icon(64), width: 64, height: 64 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("AutoOff")
            .with_inner_size([440.0, 740.0])
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "AutoOff",
        options,
        Box::new(|cc| {
            setup_style(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();

            // System tray
            let open = tray_icon::menu::MenuItem::with_id("open", "Buka AutoOff", true, None);
            let quit = tray_icon::menu::MenuItem::with_id("quit", "Keluar", true, None);
            let menu = tray_icon::menu::Menu::new();
            let _ = menu.append_items(&[&open, &quit]);
            let tray = tray_icon::TrayIconBuilder::new()
                .with_tooltip("AutoOff")
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_icon(tray_icon::Icon::from_rgba(make_icon(32), 32, 32).expect("icon"))
                .build()
                .ok();

            let show = {
                let ctx = ctx.clone();
                move || {
                    SHOWN.store(true, Ordering::Relaxed);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
            };
            let show2 = show.clone();
            if let Some(h) = show_event {
                let show3 = show.clone();
                std::thread::spawn(move || {
                    let h = HANDLE(h as *mut core::ffi::c_void);
                    while unsafe { WaitForSingleObject(h, INFINITE) } == WAIT_OBJECT_0 {
                        show3();
                    }
                });
            }
            tray_icon::TrayIconEvent::set_event_handler(Some(move |e: tray_icon::TrayIconEvent| {
                if let tray_icon::TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                } = e
                {
                    show2();
                }
            }));
            let qctx = ctx.clone();
            tray_icon::menu::MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: tray_icon::menu::MenuEvent| {
                if e.id.0 == "open" {
                    show();
                } else if e.id.0 == "quit" {
                    QUIT.store(true, Ordering::Relaxed);
                    qctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_secs(2));
                        keep_awake(false);
                        std::process::exit(0);
                    });
                }
            })));

            // Pemicu tick tiap detik (juga saat jendela tersembunyi)
            let tctx = ctx.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(1));
                tctx.request_repaint();
            });

            Ok(Box::new(App {
                s: Settings::load(),
                phase: Phase::Idle,
                samples: VecDeque::with_capacity(HIST),
                last_total: None,
                last_tick: Instant::now(),
                up_secs: 0,
                quiet_secs: 0,
                countdown_left: 0,
                session_bytes: 0.0,
                ticks: 0,
                _tray: tray,
            }))
        }),
    )
}

#[allow(dead_code)]
fn _unused(_: Vec2) {}
