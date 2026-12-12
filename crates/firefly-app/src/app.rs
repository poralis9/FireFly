use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use firefly_model::{Align, Document};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorIcon, Window, WindowId};

use crate::canvas::Canvas;
use crate::find::FindKey;
use crate::menu::Act;
use crate::ui::{FileCmd, MenuKey, Ui};
use crate::widgets::{Cmd, Dialog, PopupKind};
use crate::{filedlg, ime};

const BLINK: Duration = Duration::from_millis(530);
const MULTI_CLICK: Duration = Duration::from_millis(450);
const MESSAGE_TIME: Duration = Duration::from_secs(5);
const AUTOSAVE: Duration = Duration::from_secs(60);
const STALE: Duration = Duration::from_secs(150);

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    _context: softbuffer::Context<Rc<Window>>,
}

#[derive(Clone, Debug)]
enum Pending {
    Close,
    New,
    Open(Option<PathBuf>),
    Recover(PathBuf, Option<PathBuf>),
}

pub struct App {
    ui: Ui,
    gfx: Option<Gfx>,
    mods: ModifiersState,
    mouse: (f32, f32),
    cursor: CursorIcon,
    dragging: bool,
    last_click: Option<(Instant, f32, f32)>,
    clicks: u32,
    next_blink: Instant,
    ignore_commit: Option<String>,
    clipboard: Option<arboard::Clipboard>,
    title: String,
    path: Option<PathBuf>,
    pending: Option<Pending>,
    message_until: Option<Instant>,
    quit: bool,
    next_autosave: Instant,
    recovery: Option<PathBuf>,
    rich: Option<firefly_model::RichClip>,
    picture_clip: Option<(u64, std::sync::Arc<[u8]>, i32, i32)>,
}

fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

pub fn run(ui: Ui, path: Option<PathBuf>) -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::new()?;
    let mut app = App {
        ui,
        gfx: None,
        mods: ModifiersState::empty(),
        mouse: (0.0, 0.0),
        cursor: CursorIcon::Default,
        dragging: false,
        last_click: None,
        clicks: 0,
        next_blink: Instant::now() + BLINK,
        ignore_commit: None,
        clipboard: None,
        title: String::new(),
        path,
        pending: None,
        message_until: None,
        quit: false,
        next_autosave: Instant::now() + AUTOSAVE,
        recovery: None,
        rich: None,
        picture_clip: None,
    };
    event_loop.run_app(&mut app)
}

pub const PDF_DPI: f32 = 220.0;

pub fn pdf_bytes(ui: &mut Ui, title: &str) -> Vec<u8> {
    let mut w = crate::pdf::PdfWriter::new();
    for i in 0..ui.page_count() {
        let (Some((wpt, hpt)), Some((pw, ph, px, glyphs))) = (ui.page_size_pt(i), ui.render_page_text(i, PDF_DPI)) else { continue };
        w.add_page_text(wpt, hpt, pw, ph, &px, &glyphs);
    }
    w.finish(title, ui.fonts())
}

fn recovery_root() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?.join("Firefly")
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?
            .join("firefly")
    };
    Some(base.join("recovery"))
}

fn remove_recovery(file: &Path) {
    let _ = std::fs::remove_file(file);
    let _ = std::fs::remove_file(file.with_extension("txt"));
}

fn stale_recovery() -> Option<(PathBuf, Option<PathBuf>)> {
    stale_recovery_in(&recovery_root()?, &format!("{}-", std::process::id()), std::time::SystemTime::now())
}

fn stale_recovery_in(root: &Path, me: &str, now: std::time::SystemTime) -> Option<(PathBuf, Option<PathBuf>)> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "hwpx"))
        .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(me)))
        .filter_map(|p| {
            let t = p.metadata().ok()?.modified().ok()?;
            (now.duration_since(t).ok()? >= STALE).then_some((t, p))
        })
        .collect();
    found.sort();
    let (_, file) = found.pop()?;
    let original = std::fs::read_to_string(file.with_extension("txt")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).map(PathBuf::from);
    Some((file, original))
}

fn platform_newlines(s: &str) -> String {
    if cfg!(windows) { s.replace('\n', "\r\n") } else { s.to_string() }
}

pub fn open_document(path: &Path) -> Result<Document, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("열 수 없습니다: {e}"))?;
    let doc = if firefly_hwp::is_hwp(&bytes) {
        firefly_hwp::read(&bytes).map_err(|e| e.to_string())
    } else {
        firefly_hwpx::read(&bytes).map_err(|e| e.to_string())
    };
    doc.map_err(|e| format!("열 수 없습니다: {e}"))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

impl App {
    fn window(&self) -> Option<&Rc<Window>> {
        self.gfx.as_ref().map(|g| &g.window)
    }

    fn redraw(&self) {
        if let Some(w) = self.window() {
            w.request_redraw();
        }
    }

    fn after_input(&mut self) {
        if let Some(fc) = self.ui.pending_file.take() {
            self.file_cmd(Some(fc));
        }
        self.ui.caret_on = true;
        self.next_blink = Instant::now() + BLINK;
        if self.ui.message.is_some() && self.message_until.is_none() {
            self.message_until = Some(Instant::now() + MESSAGE_TIME);
        }
        self.update_title();
        self.redraw();
    }

    fn doc_name(&self) -> String {
        self.path.as_deref().map_or_else(|| "새 문서".to_string(), file_name)
    }

    fn update_title(&mut self) {
        let mark = if self.ui.editor.is_modified() { "* " } else { "" };
        let title = format!("{mark}{} - Firefly", self.doc_name());
        if title != self.title {
            if let Some(w) = self.window() {
                w.set_title(&title);
            }
            self.title = title;
        }
    }

    fn notify(&mut self, text: impl Into<String>, error: bool) {
        self.ui.message = Some((text.into(), error));
        self.message_until = Some(Instant::now() + MESSAGE_TIME);
        self.redraw();
    }

    fn request(&mut self, action: Pending) {
        if !self.ui.editor.is_modified() {
            self.perform(action);
            return;
        }
        let what = match action {
            Pending::Close => "닫기 전에",
            Pending::New => "새 문서를 열기 전에",
            Pending::Open(_) => "다른 문서를 열기 전에",
            Pending::Recover(..) => return,
        };
        self.ui.close_popup();
        self.ui.dialog = Some(Dialog {
            message: "저장하지 않은 내용이 있습니다".into(),
            detail: format!("{what} '{}'을(를) 저장할까요?", self.doc_name()),
            buttons: vec!["저장", "저장 안 함", "취소"],
            hover: None,
        });
        self.pending = Some(action);
        self.redraw();
    }

    fn dialog_result(&mut self, button: usize) {
        self.ui.dialog = None;
        let Some(action) = self.pending.take() else { return };
        if let Pending::Recover(file, original) = action {
            match button {
                0 => self.recover(&file, original),
                1 => remove_recovery(&file),
                _ => {}
            }
            self.redraw();
            return;
        }
        match button {
            0 => {
                if self.save(false) {
                    self.perform(action);
                }
            }
            1 => self.perform(action),
            _ => {}
        }
        self.redraw();
    }

    fn perform(&mut self, action: Pending) {
        match action {
            Pending::Close => {
                self.discard_recovery();
                self.quit = true;
            }
            Pending::New => {
                self.discard_recovery();
                self.ui.load(Document::new());
                self.path = None;
                self.notify("새 문서", false);
            }
            Pending::Open(path) => {
                let path = match path {
                    Some(p) => Some(p),
                    None if filedlg::AVAILABLE => self.window().cloned().and_then(|w| filedlg::open(&w)),
                    None => {
                        self.notify("이 운영체제에서는 아직 파일 대화상자가 없습니다. 파일을 창에 끌어다 놓으세요.", true);
                        None
                    }
                };
                if let Some(p) = path {
                    self.discard_recovery();
                    self.open_path(&p);
                }
            }
            Pending::Recover(..) => {}
        }
        self.update_title();
    }

    fn open_path(&mut self, path: &Path) {
        match open_document(path) {
            Ok(doc) => {
                self.ui.load(doc);
                self.path = Some(path.to_path_buf());
                self.notify(format!("열었습니다: {}", file_name(path)), false);
            }
            Err(e) => self.notify(e, true),
        }
        self.update_title();
    }

    fn save(&mut self, save_as: bool) -> bool {
        self.ui.eq_settle();
        let ext = |p: &Path| p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let known = |p: &Path| matches!(ext(p).as_str(), "hwp" | "hwpx");
        let target = match &self.path {
            Some(p) if !save_as && known(p) => Some(p.clone()),
            current => {
                if !filedlg::AVAILABLE {
                    self.notify("이 운영체제에서는 아직 저장 대화상자가 없습니다.", true);
                    return false;
                }
                let suggest = current.as_ref().map(|p| if known(p) { p.clone() } else { p.with_extension("hwpx") });
                self.window().cloned().and_then(|w| filedlg::save(&w, suggest.as_deref()))
            }
        };
        let Some(mut path) = target else { return false };
        if !known(&path) {
            path.set_extension("hwpx");
        }
        let result = if ext(&path) == "hwp" {
            firefly_hwp::write_file(&path, &self.ui.editor.doc).map_err(|e| e.to_string())
        } else {
            firefly_hwpx::write_file(&path, &self.ui.editor.doc).map_err(|e| e.to_string())
        };
        match result {
            Ok(()) => {
                self.ui.editor.mark_saved();
                self.discard_recovery();
                self.notify(format!("저장했습니다: {}", file_name(&path)), false);
                self.path = Some(path);
                self.update_title();
                true
            }
            Err(e) => {
                self.notify(format!("저장하지 못했습니다: {e}"), true);
                false
            }
        }
    }

    fn run_cmd(&mut self, cmd: Cmd) {
        let fc = self.ui.exec(cmd);
        self.file_cmd(fc);
    }

    fn file_cmd(&mut self, fc: Option<FileCmd>) {
        match fc {
            Some(FileCmd::New) => self.request(Pending::New),
            Some(FileCmd::Open) => self.request(Pending::Open(None)),
            Some(FileCmd::Save) => {
                self.save(self.mods.shift_key());
            }
            Some(FileCmd::Picture) => self.insert_picture(),
            Some(FileCmd::SaveAs) => {
                self.save(true);
            }
            Some(FileCmd::Quit) => self.request(Pending::Close),
            Some(FileCmd::Cut) => self.cut(),
            Some(FileCmd::Copy) => self.copy(),
            Some(FileCmd::Paste) => self.paste(),
            Some(FileCmd::Print) => self.print(),
            Some(FileCmd::ExportPdf) => self.export_pdf(),
            None => {}
        }
    }

    fn print(&mut self) {
        self.ui.eq_settle();
        self.ui.close_popup();
        let Some(w) = self.window().cloned() else { return };
        let title = self.doc_name();
        match crate::print::print(&w, &mut self.ui, &title) {
            Ok(0) => {}
            Ok(n) => self.notify(format!("{n}쪽을 인쇄했습니다"), false),
            Err(e) => self.notify(e, true),
        }
        self.after_input();
    }

    fn export_pdf(&mut self) {
        self.ui.eq_settle();
        let Some(w) = self.window().cloned() else { return };
        if !filedlg::AVAILABLE {
            self.notify("이 운영체제에서는 아직 저장 대화상자가 없습니다.", true);
            return;
        }
        let suggest = self.path.as_ref().map(|p| p.with_extension("pdf"));
        let Some(path) = filedlg::save_pdf(&w, suggest.as_deref()) else { return };
        let title = self.doc_name();
        let bytes = pdf_bytes(&mut self.ui, &title);
        match std::fs::write(&path, bytes) {
            Ok(()) => self.notify(format!("PDF로 내보냈습니다: {}", file_name(&path)), false),
            Err(e) => self.notify(format!("PDF를 쓰지 못했습니다: {e}"), true),
        }
        self.after_input();
    }

    fn insert_picture(&mut self) {
        let Some(g) = self.gfx.as_ref() else { return };
        let Some(path) = filedlg::open_picture(&g.window) else { return };
        match std::fs::read(&path) {
            Ok(data) => self.ui.insert_picture(data),
            Err(e) => self.notify(format!("그림을 읽지 못했습니다: {e}"), true),
        }
        self.after_input();
    }

    fn autosave(&mut self) {
        let Some(root) = recovery_root() else { return };
        if std::fs::create_dir_all(&root).is_err() {
            return;
        }
        let file = self.recovery.get_or_insert_with(|| {
            let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            root.join(format!("{}-{stamp}.hwpx", std::process::id()))
        });
        let file = file.clone();
        if firefly_hwpx::write_file(&file, &self.ui.editor.doc).is_ok() {
            let original = self.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            let _ = std::fs::write(file.with_extension("txt"), original);
        }
    }

    fn discard_recovery(&mut self) {
        if let Some(f) = self.recovery.take() {
            remove_recovery(&f);
        }
    }

    fn offer_recovery(&mut self) {
        if self.ui.dialog.is_some() || self.pending.is_some() {
            return;
        }
        let Some((file, original)) = stale_recovery() else { return };
        let name = original.as_deref().map_or_else(|| "이름 없는 문서".to_string(), file_name);
        self.ui.dialog = Some(Dialog {
            message: "복구할 문서가 있습니다".into(),
            detail: format!("'{name}'을(를) 저장하지 못하고 끝난 것 같습니다. 복구할까요?"),
            buttons: vec!["복구", "버리기", "나중에"],
            hover: None,
        });
        self.pending = Some(Pending::Recover(file, original));
    }

    fn recover(&mut self, file: &Path, original: Option<PathBuf>) {
        match open_document(file) {
            Ok(doc) => {
                self.ui.load(doc);
                self.ui.editor.mark_unsaved();
                self.path = original.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("hwpx")));
                remove_recovery(file);
                self.notify("복구했습니다. 저장해 주세요.", false);
            }
            Err(e) => self.notify(format!("복구하지 못했습니다: {e}"), true),
        }
        self.update_title();
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    fn copy_picture(&mut self) -> bool {
        if self.ui.find_active() {
            return false;
        }
        let Some((data, pic)) = self.ui.selected_picture_source() else { return false };
        let Some(img) = crate::image::decode(&data) else { return false };
        let (Some(png), dib) = (crate::clipimg::encode_png(&img), crate::clipimg::dib_bytes(&img)) else { return false };
        if !crate::clipimg::write(&png, &dib) {
            return false;
        }
        self.rich = None;
        self.picture_clip = Some((fingerprint(&png), data, pic.width, pic.height));
        true
    }

    fn copy_drawing(&mut self) -> bool {
        if self.ui.find_active() || !self.ui.copy_drawing() {
            return false;
        }
        self.rich = None;
        if let Some(cb) = self.clipboard() {
            let _ = cb.clear();
        }
        true
    }

    fn copy_cells(&mut self) -> bool {
        if self.ui.find_active() {
            return false;
        }
        let Some(rc) = self.ui.copy_cells() else { return false };
        let text = platform_newlines(&rc.plain());
        self.rich = Some(rc);
        self.picture_clip = None;
        self.ui.forget_drawing_clip();
        if let Some(cb) = self.clipboard() {
            let _ = cb.set_text(text);
        }
        true
    }

    fn copy(&mut self) {
        if self.ui.eq_active() {
            if let (Some(t), Some(cb)) = (self.ui.eq_selected_text(), self.clipboard()) {
                let _ = cb.set_text(t);
            }
            return;
        }
        if self.copy_picture() || self.copy_drawing() || self.copy_cells() {
            return;
        }
        if !self.ui.find_active() {
            self.rich = self.ui.editor.copy_rich();
            if self.rich.is_some() {
                self.ui.forget_drawing_clip();
            }
        }
        let text = if self.ui.find_active() { self.ui.find_selected_text() } else { self.ui.copy_text() };
        if let Some(t) = text {
            let t = platform_newlines(&t);
            if let Some(cb) = self.clipboard() {
                let _ = cb.set_text(t);
            }
        }
    }

    fn cut(&mut self) {
        if self.ui.eq_active() {
            if let Some(t) = self.ui.eq_cut_text() {
                if let Some(cb) = self.clipboard() {
                    let _ = cb.set_text(t);
                }
            }
            return;
        }
        if self.copy_picture() {
            self.ui.delete_selected_picture();
            return;
        }
        if self.copy_drawing() {
            self.ui.drawing_op(crate::ui::DrawOp::Delete);
            return;
        }
        if self.copy_cells() {
            self.ui.cut_cells();
            return;
        }
        if !self.ui.find_active() {
            self.rich = self.ui.editor.copy_rich();
            if self.rich.is_some() {
                self.ui.forget_drawing_clip();
            }
        }
        let text = if self.ui.find_active() { self.ui.find_cut_text() } else { self.ui.cut_text() };
        if let Some(t) = text {
            let t = platform_newlines(&t);
            if let Some(cb) = self.clipboard() {
                let _ = cb.set_text(t);
            }
        }
    }

    fn paste_picture(&mut self) -> bool {
        let Some(bytes) = crate::clipimg::read() else { return false };
        let own = self.picture_clip.clone().filter(|(fp, ..)| *fp == fingerprint(&bytes));
        match own {
            Some((_, data, w, h)) => self.ui.insert_picture_sized(data.to_vec(), Some((w, h))),
            None => self.ui.insert_picture(bytes),
        }
        true
    }

    fn paste(&mut self) {
        let text = self.clipboard().and_then(|cb| cb.get_text().ok()).filter(|t| !t.is_empty());
        if self.ui.eq_active() {
            if let Some(t) = text {
                self.ui.eq_type(&t);
            }
            return;
        }
        let Some(text) = text else {
            if !self.ui.find_active() && !self.paste_picture() {
                match self.rich.clone().filter(|r| r.has_objects() && r.plain().is_empty()) {
                    Some(rc) => self.ui.paste_rich(&rc),
                    None => {
                        self.ui.paste_drawing();
                    }
                }
            }
            return;
        };
        if self.ui.find_active() {
            self.ui.find_type(&text);
            return;
        }
        let text: String =
            text.replace("\r\n", "\n").chars().filter(|&c| c != '\u{FEFF}').map(|c| if c == '\r' { '\n' } else { c }).collect();
        if let Some(rc) = self.rich.clone().filter(|r| r.plain() == text) {
            self.ui.paste_rich(&rc);
            return;
        }
        self.ui.type_text(&text);
    }

    fn on_key_modal(&mut self, ev: &KeyEvent) -> bool {
        if self.ui.dialog.is_some() {
            match &ev.logical_key {
                Key::Named(NamedKey::Enter) => self.dialog_result(0),
                Key::Named(NamedKey::Escape) => self.dialog_result(usize::MAX),
                _ => {}
            }
            return true;
        }
        if self.ui.menu_is_open() {
            match &ev.logical_key {
                Key::Named(NamedKey::Escape) | Key::Named(NamedKey::F10) => self.ui.menu_close(),
                Key::Named(NamedKey::ArrowDown) => self.ui.menu_key(MenuKey::Down),
                Key::Named(NamedKey::ArrowUp) => self.ui.menu_key(MenuKey::Up),
                Key::Named(NamedKey::ArrowLeft) => self.ui.menu_key(MenuKey::Left),
                Key::Named(NamedKey::ArrowRight) => self.ui.menu_key(MenuKey::Right),
                Key::Named(NamedKey::Enter) => {
                    let fc = self.ui.menu_enter();
                    self.file_cmd(fc);
                }
                Key::Named(NamedKey::Process) => {}
                _ => {
                    self.ui.menu_close();
                    return false;
                }
            }
            return true;
        }
        if self.ui.eq_active() && self.on_key_eq(ev) {
            return true;
        }
        if self.ui.find_active() && self.on_key_find(ev) {
            return true;
        }
        if self.ui.panel_open() {
            let editing = self.ui.panel_editing();
            match &ev.logical_key {
                Key::Named(NamedKey::Escape) => self.ui.panel_escape(),
                Key::Named(NamedKey::Enter) if editing => self.ui.panel_commit(None),
                Key::Named(NamedKey::Tab) if editing => self.ui.panel_commit(Some(if self.mods.shift_key() { -1 } else { 1 })),
                Key::Named(NamedKey::Backspace) if editing => self.ui.panel_backspace(),
                Key::Named(NamedKey::ArrowUp) if editing => self.ui.sheet_arrow(1),
                Key::Named(NamedKey::ArrowDown) if editing => self.ui.sheet_arrow(-1),
                Key::Named(NamedKey::Process) => {}
                _ if editing => {
                    if let Some(t) = &ev.text {
                        self.ui.panel_type(t);
                    }
                }
                _ => {
                    self.ui.close_panel();
                    return false;
                }
            }
            return true;
        }
        let Some(kind) = self.ui.popup_kind() else { return false };
        let row = if kind.is_grid() { kind.grid().0 as i32 } else { 1 };
        match &ev.logical_key {
            Key::Named(NamedKey::Escape) => self.ui.close_popup(),
            Key::Named(NamedKey::Enter) => self.ui.popup_enter(),
            Key::Named(NamedKey::ArrowDown) => self.ui.popup_move(row),
            Key::Named(NamedKey::ArrowUp) => self.ui.popup_move(-row),
            Key::Named(NamedKey::ArrowRight) if kind.is_grid() => self.ui.popup_move(1),
            Key::Named(NamedKey::ArrowLeft) if kind.is_grid() => self.ui.popup_move(-1),
            Key::Named(NamedKey::Backspace) if kind == PopupKind::Fonts => self.ui.popup_backspace(),
            Key::Named(NamedKey::Process) => {}
            _ if kind == PopupKind::Fonts => {
                if let Some(t) = &ev.text {
                    let s: String = t.chars().filter(|c| !c.is_control()).collect();
                    if !s.is_empty() && !self.mods.control_key() {
                        self.ui.popup_type(&s);
                    }
                }
            }
            _ => {
                self.ui.close_popup();
                return false;
            }
        }
        true
    }

    fn on_key_eq(&mut self, ev: &KeyEvent) -> bool {
        let (ctrl, shift) = (self.mods.control_key(), self.mods.shift_key());
        match &ev.logical_key {
            Key::Named(NamedKey::Escape) => self.ui.eq_cancel(),
            Key::Named(NamedKey::Enter) => self.ui.eq_commit(),
            Key::Named(NamedKey::ArrowLeft) => self.ui.eq_key(FindKey::Left, shift),
            Key::Named(NamedKey::ArrowRight) => self.ui.eq_key(FindKey::Right, shift),
            Key::Named(NamedKey::Home) => self.ui.eq_key(FindKey::Home, shift),
            Key::Named(NamedKey::End) => self.ui.eq_key(FindKey::End, shift),
            Key::Named(NamedKey::Backspace) => self.ui.eq_key(FindKey::Backspace, false),
            Key::Named(NamedKey::Delete) => self.ui.eq_key(FindKey::Delete, false),
            Key::Named(NamedKey::Process) | Key::Named(NamedKey::Tab) => {}
            _ if ctrl => match ev.physical_key {
                PhysicalKey::Code(KeyCode::KeyA) => self.ui.eq_key(FindKey::SelectAll, false),
                PhysicalKey::Code(KeyCode::KeyC) => self.copy(),
                PhysicalKey::Code(KeyCode::KeyX) => self.cut(),
                PhysicalKey::Code(KeyCode::KeyV) => self.paste(),
                _ => {}
            },
            _ => {
                if let Some(t) = &ev.text {
                    let s: String = t.chars().filter(|c| !c.is_control()).collect();
                    if !s.is_empty() {
                        self.ui.eq_type(&s);
                    }
                }
            }
        }
        true
    }

    fn on_key_find(&mut self, ev: &KeyEvent) -> bool {
        let (ctrl, shift) = (self.mods.control_key(), self.mods.shift_key());
        match &ev.logical_key {
            Key::Named(NamedKey::Escape) => self.ui.find_close(),
            Key::Named(NamedKey::Enter) if self.ui.find_in_replace_field() => self.ui.find_replace_current(),
            Key::Named(NamedKey::Enter) | Key::Named(NamedKey::F3) => self.ui.find_next(if shift { -1 } else { 1 }),
            Key::Named(NamedKey::Tab) => self.ui.find_switch_field(),
            Key::Named(NamedKey::ArrowLeft) => self.ui.find_key(FindKey::Left, shift),
            Key::Named(NamedKey::ArrowRight) => self.ui.find_key(FindKey::Right, shift),
            Key::Named(NamedKey::Home) => self.ui.find_key(FindKey::Home, shift),
            Key::Named(NamedKey::End) => self.ui.find_key(FindKey::End, shift),
            Key::Named(NamedKey::Backspace) => self.ui.find_key(FindKey::Backspace, false),
            Key::Named(NamedKey::Delete) => self.ui.find_key(FindKey::Delete, false),
            Key::Named(NamedKey::Process) => {}
            _ if ctrl => match ev.physical_key {
                PhysicalKey::Code(KeyCode::KeyA) => self.ui.find_key(FindKey::SelectAll, false),
                PhysicalKey::Code(KeyCode::KeyC) => self.copy(),
                PhysicalKey::Code(KeyCode::KeyX) => self.cut(),
                PhysicalKey::Code(KeyCode::KeyV) => self.paste(),
                PhysicalKey::Code(KeyCode::KeyF) => self.ui.find_open(false),
                PhysicalKey::Code(KeyCode::KeyH) => self.ui.find_open(true),
                _ => return false,
            },
            _ => {
                if let Some(t) = &ev.text {
                    let s: String = t.chars().filter(|c| !c.is_control()).collect();
                    if !s.is_empty() {
                        self.ui.find_type(&s);
                    }
                }
            }
        }
        true
    }

    fn on_key(&mut self, ev: &KeyEvent) {
        if self.on_key_modal(ev) {
            return;
        }
        let ctrl = self.mods.control_key();
        let shift = self.mods.shift_key();
        let alt = self.mods.alt_key();
        if let Key::Named(k) = &ev.logical_key {
            let ui = &mut self.ui;
            let handled = match k {
                NamedKey::Process => true,
                NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::ArrowUp | NamedKey::ArrowDown => {
                    let (dx, dy) = match k {
                        NamedKey::ArrowLeft => (-1, 0),
                        NamedKey::ArrowRight => (1, 0),
                        NamedKey::ArrowUp => (0, -1),
                        _ => (0, 1),
                    };
                    let done = match (ctrl, shift || alt) {
                        (true, false) => ui.resize_cells_by_key(dx, dy),
                        (false, true) => ui.resize_cells_only(dx, dy),
                        (false, false) => ui.block_arrow(dy, dx),
                        _ => false,
                    };
                    if !done {
                        if dx != 0 { ui.move_horiz(dx, ctrl, shift) } else { ui.move_vert(dy, shift) }
                    }
                    true
                }
                NamedKey::Home => {
                    ui.home(ctrl, shift);
                    true
                }
                NamedKey::End => {
                    ui.end(ctrl, shift);
                    true
                }
                NamedKey::PageUp => {
                    ui.page_move(-1, shift);
                    true
                }
                NamedKey::PageDown => {
                    ui.page_move(1, shift);
                    true
                }
                NamedKey::Backspace => {
                    ui.backspace(ctrl);
                    true
                }
                NamedKey::Delete if shift => {
                    self.cut();
                    true
                }
                NamedKey::Delete => {
                    ui.delete(ctrl);
                    true
                }
                NamedKey::Insert if shift => {
                    self.paste();
                    true
                }
                NamedKey::Insert if ctrl => {
                    self.copy();
                    true
                }
                NamedKey::Enter if ctrl && shift => {
                    ui.column_break();
                    true
                }
                NamedKey::Enter if ctrl => {
                    ui.page_break();
                    true
                }
                NamedKey::Enter => {
                    if shift { ui.line_break() } else { ui.split_paragraph() }
                    true
                }
                NamedKey::Tab if !ctrl => {
                    ui.tab(shift);
                    true
                }
                NamedKey::Escape if ui.shape_tool_active() => {
                    ui.cancel_shape_tool();
                    true
                }
                NamedKey::Escape => {
                    ui.escape();
                    true
                }
                NamedKey::F5 => {
                    ui.cell_block();
                    true
                }
                NamedKey::F3 => {
                    ui.find_next(if shift { -1 } else { 1 });
                    true
                }
                NamedKey::F6 => {
                    let fc = ui.run_act(Act::Styles);
                    self.file_cmd(fc);
                    true
                }
                NamedKey::F7 => {
                    let fc = ui.run_act(Act::PageSetup);
                    self.file_cmd(fc);
                    true
                }
                NamedKey::F10 => {
                    ui.menu_open_first();
                    true
                }
                _ => false,
            };
            if handled {
                return;
            }
        }
        if alt && !ctrl && !shift {
            let act = match ev.physical_key {
                PhysicalKey::Code(KeyCode::KeyL) => Some(Act::CharFormat),
                PhysicalKey::Code(KeyCode::KeyT) => Some(Act::ParaFormat),
                _ => None,
            };
            if let Some(act) = act {
                let fc = self.ui.run_act(act);
                self.file_cmd(fc);
                return;
            }
        }
        if ctrl && alt && ev.physical_key == PhysicalKey::Code(KeyCode::KeyF) {
            self.run_cmd(Cmd::Footnote);
            return;
        }
        if ctrl && alt && ev.physical_key == PhysicalKey::Code(KeyCode::KeyT) {
            self.run_cmd(Cmd::Table);
            return;
        }
        if ctrl && alt && ev.physical_key == PhysicalKey::Code(KeyCode::KeyI) {
            self.run_cmd(Cmd::Picture);
            return;
        }
        if ctrl && alt && ev.physical_key == PhysicalKey::Code(KeyCode::KeyM) {
            self.ui.eq_open();
            return;
        }
        if ctrl && !alt {
            if let PhysicalKey::Code(code) = ev.physical_key {
                let z = self.ui.zoom();
                match code {
                    KeyCode::KeyA => self.ui.select_all(),
                    KeyCode::KeyC => self.copy(),
                    KeyCode::KeyX => self.cut(),
                    KeyCode::KeyV => self.paste(),
                    KeyCode::KeyZ if shift => self.ui.redo(),
                    KeyCode::KeyZ => self.ui.undo(),
                    KeyCode::KeyY => self.ui.redo(),
                    KeyCode::KeyF => self.ui.find_open(false),
                    KeyCode::KeyH => self.ui.find_open(true),
                    KeyCode::KeyN => self.request(Pending::New),
                    KeyCode::KeyO => self.request(Pending::Open(None)),
                    KeyCode::KeyS => {
                        self.save(shift);
                    }
                    KeyCode::KeyB => self.run_cmd(Cmd::Bold),
                    KeyCode::KeyI => self.run_cmd(Cmd::Italic),
                    KeyCode::KeyU => self.run_cmd(Cmd::Underline),
                    KeyCode::KeyL => self.ui.set_align(Align::Left),
                    KeyCode::KeyE => self.ui.set_align(Align::Center),
                    KeyCode::KeyR => self.ui.set_align(Align::Right),
                    KeyCode::KeyJ => self.ui.set_align(Align::Justify),
                    KeyCode::Digit7 | KeyCode::Numpad7 if shift => _ = self.ui.run_act(Act::ListNumber),
                    KeyCode::Digit8 | KeyCode::Numpad8 if shift => _ = self.ui.run_act(Act::ListBullet),
                    KeyCode::BracketLeft if shift => _ = self.ui.run_act(Act::IndentLess),
                    KeyCode::BracketRight if shift => _ = self.ui.run_act(Act::IndentMore),
                    KeyCode::KeyQ => self.request(Pending::Close),
                    KeyCode::KeyP => self.print(),
                    KeyCode::BracketLeft => self.ui.step_size(-1),
                    KeyCode::BracketRight => self.ui.step_size(1),
                    KeyCode::Equal | KeyCode::NumpadAdd => self.ui.set_zoom(z * 1.1, None),
                    KeyCode::Minus | KeyCode::NumpadSubtract => self.ui.set_zoom(z / 1.1, None),
                    KeyCode::Digit0 | KeyCode::Numpad0 => self.ui.set_zoom(1.0, None),
                    _ => {}
                }
            }
            return;
        }
        if let Some(t) = &ev.text {
            let s: String = t.chars().filter(|c| !c.is_control()).collect();
            if !s.is_empty() {
                self.ui.type_text(&s);
            }
        }
    }

    fn on_ime(&mut self, ime: Ime) {
        if self.ui.dialog.is_some() {
            return;
        }
        match ime {
            Ime::Preedit(..) if self.ui.panel_editing() => {}
            Ime::Commit(text) if self.ui.panel_editing() => self.ui.panel_type(&text),
            Ime::Preedit(text, _) if self.ui.eq_active() => self.ui.eq_set_preedit(text),
            Ime::Commit(text) if self.ui.eq_active() => self.ui.eq_type(&text),
            Ime::Preedit(text, _) if self.ui.find_active() => self.ui.find_set_preedit(text),
            Ime::Commit(text) if self.ui.find_active() => self.ui.find_type(&text),
            Ime::Preedit(text, cursor) => {
                if !text.is_empty() {
                    self.ignore_commit = None;
                }
                self.ui.set_preedit(text, cursor);
            }
            Ime::Commit(text) => {
                if self.ignore_commit.as_deref() == Some(text.as_str()) {
                    self.ignore_commit = None;
                    return;
                }
                if self.ui.popup_type(&text) {
                    return;
                }
                self.ui.take_preedit();
                self.ui.type_text(&text);
            }
            Ime::Enabled | Ime::Disabled => {}
        }
    }

    fn finish_composition(&mut self) {
        if let Some(text) = self.ui.take_preedit() {
            self.ui.type_text(&text);
            self.ignore_commit = Some(text);
            if let Some(w) = self.window() {
                ime::complete_composition(w);
            }
        }
    }

    fn on_press(&mut self) {
        let (x, y) = self.mouse;
        if self.ui.dialog.is_some() {
            if let Some(i) = self.ui.dialog_button_at(x, y) {
                self.dialog_result(i);
            }
            self.after_input();
            return;
        }
        let (menu_used, fc) = self.ui.menu_press(x, y);
        if menu_used || self.ui.menu_is_open() {
            self.file_cmd(fc);
            self.after_input();
            return;
        }
        let was_open = self.ui.open_dropdown();
        if was_open.is_some() || self.ui.panel_open() {
            let inside = self.ui.dropdown_click(x, y);
            if inside || !self.ui.in_toolbar(y) {
                self.after_input();
                return;
            }
        }
        self.finish_composition();
        if self.ui.in_toolbar(y) {
            if let Some(cmd) = self.ui.toolbar_hit(x, y).filter(|&c| was_open != Some(c)) {
                self.ui.toolbar_press(cmd);
            }
            self.after_input();
            return;
        }
        if self.ui.in_find_bar(y) {
            self.ui.find_press(x, y, self.mods.shift_key());
            self.after_input();
            return;
        }
        if self.ui.in_eq_bar(y) {
            self.ui.eq_press(x, y, self.mods.shift_key());
            self.after_input();
            return;
        }
        if !self.ui.in_document_area(y) {
            return;
        }
        if self.ui.eq_open_now() {
            self.ui.eq_commit();
        }
        self.ui.find_blur();
        if self.ui.shape_tool_active() {
            self.ui.begin_shape_draw(x, y);
            self.after_input();
            return;
        }
        if let Some(hit) = self.ui.picture_handle_at(x, y).or_else(|| self.ui.picture_move_at(x, y)) {
            let crop = self.mods.control_key() && hit.handle != crate::ui::MOVE_HANDLE;
            self.ui.begin_picture_drag_mode(hit, x, y, crop);
            self.after_input();
            return;
        }
        if let Some(hit) = self.ui.border_at(x, y) {
            self.ui.begin_border_drag(hit, x, y);
            self.after_input();
            return;
        }
        if self.mods.shift_key() && self.ui.toggle_multi_at(x, y) {
            self.after_input();
            return;
        }
        if !self.mods.shift_key() && self.ui.select_picture_at(x, y) {
            self.after_input();
            return;
        }
        let now = Instant::now();
        self.clicks = match self.last_click {
            Some((t, px, py)) if now - t < MULTI_CLICK && (px - x).abs() < 4.0 && (py - y).abs() < 4.0 => {
                self.clicks % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((now, x, y));
        self.ui.click(x, y, self.clicks, self.mods.shift_key());
        self.dragging = true;
        self.after_input();
    }

    fn on_release(&mut self) {
        self.dragging = false;
        if self.ui.shape_drawing() {
            self.ui.end_shape_draw();
            self.after_input();
            return;
        }
        if self.ui.border_dragging() {
            self.ui.end_border_drag();
            self.after_input();
            return;
        }
        if self.ui.picture_dragging() {
            self.ui.end_picture_drag();
            self.after_input();
            return;
        }
        if self.ui.toolbar_pressed() {
            let (x, y) = self.mouse;
            if let Some(cmd) = self.ui.toolbar_release(x, y) {
                self.run_cmd(cmd);
            }
            self.after_input();
        }
    }

    fn paint(&mut self) {
        let Some(g) = self.gfx.as_mut() else { return };
        let size = g.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if g.surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buf) = g.surface.buffer_mut() else { return };
        self.ui.render(&mut Canvas::new(&mut buf[..], size.width as usize, size.height as usize));
        let _ = buf.present();
        let (x, y, ch) = self.ui.caret_screen_rect();
        g.window.set_ime_cursor_area(PhysicalPosition::new(x as f64, y as f64), PhysicalSize::new(1.0f64, ch as f64));
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Firefly").with_inner_size(LogicalSize::new(1180.0, 900.0));
        let window = Rc::new(el.create_window(attrs).expect("창을 만들 수 없습니다"));
        let context = softbuffer::Context::new(window.clone()).expect("화면 버퍼를 만들 수 없습니다");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("화면 버퍼를 만들 수 없습니다");
        window.set_ime_allowed(true);
        let size = window.inner_size();
        self.ui.set_viewport(size.width, size.height, window.scale_factor() as f32);
        self.gfx = Some(Gfx { window, surface, _context: context });
        self.update_title();
        self.offer_recovery();
        self.redraw();
    }

    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = cause {
            let now = Instant::now();
            if self.message_until.is_some_and(|t| t <= now) {
                self.message_until = None;
                self.ui.message = None;
                self.redraw();
            }
            if now >= self.next_autosave {
                self.next_autosave = now + AUTOSAVE;
                if self.ui.editor.is_modified() && !self.ui.eq_open_now() {
                    self.autosave();
                }
            }
            if now >= self.next_blink {
                if self.ui.focused {
                    self.ui.caret_on = !self.ui.caret_on;
                    self.redraw();
                }
                self.next_blink = now + BLINK;
            }
        }
    }

    fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.request(Pending::Close),
            WindowEvent::RedrawRequested => self.paint(),
            WindowEvent::Resized(size) => {
                let sf = self.window().map_or(1.0, |w| w.scale_factor()) as f32;
                self.ui.set_viewport(size.width, size.height, sf);
                self.redraw();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(size) = self.window().map(|w| w.inner_size()) {
                    self.ui.set_viewport(size.width, size.height, scale_factor as f32);
                }
                self.redraw();
            }
            WindowEvent::Focused(focused) => {
                self.ui.focused = focused;
                self.dragging = false;
                self.ui.end_border_drag();
                self.ui.end_picture_drag();
                self.ui.end_shape_draw();
                self.after_input();
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                if event.state == ElementState::Pressed && !is_synthetic {
                    self.on_key(&event);
                    self.after_input();
                }
            }
            WindowEvent::Ime(ime) => {
                self.on_ime(ime);
                self.after_input();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x as f32, position.y as f32);
                if self.ui.shape_drawing() {
                    self.ui.shape_draw_to(self.mouse.0, self.mouse.1);
                    self.redraw();
                } else if self.ui.border_dragging() {
                    self.ui.border_drag_to(self.mouse.0, self.mouse.1);
                    self.redraw();
                } else if self.ui.picture_dragging() {
                    self.ui.picture_drag_to(self.mouse.0, self.mouse.1);
                    self.redraw();
                } else if self.dragging {
                    self.ui.drag(self.mouse.0, self.mouse.1);
                    self.after_input();
                } else {
                    if self.ui.hover(self.mouse.0, self.mouse.1) {
                        self.redraw();
                    }
                    let (mx, my) = self.mouse;
                    let modal = self.ui.dialog.is_some() || self.ui.over_dropdown(mx, my);
                    let handle = if modal { None } else { self.ui.picture_handle_at(mx, my) };
                    let icon = match (modal, handle, self.ui.border_at(mx, my)) {
                        (true, ..) => CursorIcon::Default,
                        _ if self.ui.shape_tool_active() && self.ui.in_document_area(my) => CursorIcon::Crosshair,
                        (false, Some(h), _) => match h.handle {
                            0 | 4 => CursorIcon::NwseResize,
                            2 | 6 => CursorIcon::NeswResize,
                            1 | 5 => CursorIcon::NsResize,
                            _ => CursorIcon::EwResize,
                        },
                        (false, None, Some(b)) => if b.vertical { CursorIcon::EwResize } else { CursorIcon::NsResize },
                        (false, None, None) if self.ui.picture_move_at(mx, my).is_some() => CursorIcon::Move,
                        (false, None, None) if self.ui.picture_at(mx, my).is_some() => CursorIcon::Default,
                        (false, None, None) if self.ui.in_document_area(my) => CursorIcon::Text,
                        _ => CursorIcon::Default,
                    };
                    if icon != self.cursor {
                        self.cursor = icon;
                        if let Some(w) = self.window() {
                            w.set_cursor(icon);
                        }
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                if self.ui.hover(-1.0, -1.0) {
                    self.redraw();
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => match state {
                ElementState::Pressed => self.on_press(),
                ElementState::Released => self.on_release(),
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let line = 48.0 * self.ui.scale();
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * line, y * line),
                    MouseScrollDelta::PixelDelta(p) => (p.x as f32, p.y as f32),
                };
                let (mx, my) = self.mouse;
                let lines = if dy > 0.0 { -3 } else { 3 };
                if self.ui.dialog.is_some() || self.ui.dropdown_wheel(mx, my, lines, self.mods.control_key()) {
                } else if self.mods.control_key() {
                    let f = if dy > 0.0 { 1.1 } else { 1.0 / 1.1 };
                    self.ui.set_zoom(self.ui.zoom() * f, Some(my));
                } else if self.mods.shift_key() {
                    self.ui.scroll_x_by_px(-dy);
                } else {
                    self.ui.scroll_x_by_px(-dx);
                    self.ui.scroll_by_px(-dy);
                }
                self.redraw();
            }
            WindowEvent::DroppedFile(path) => {
                let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "gif") {
                    match std::fs::read(&path) {
                        Ok(data) => self.ui.insert_picture(data),
                        Err(e) => self.notify(format!("그림을 읽지 못했습니다: {e}"), true),
                    }
                    self.after_input();
                } else {
                    self.request(Pending::Open(Some(path)));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.quit {
            el.exit();
            return;
        }
        let mut wake = self.next_blink;
        if let Some(t) = self.message_until {
            wake = wake.min(t);
        }
        let autosave = self.ui.editor.is_modified();
        if autosave {
            wake = if self.ui.focused || self.message_until.is_some() { wake.min(self.next_autosave) } else { self.next_autosave };
        }
        el.set_control_flow(if self.ui.focused || self.message_until.is_some() || autosave {
            ControlFlow::WaitUntil(wake)
        } else {
            ControlFlow::Wait
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    fn touch(path: &Path, age: Duration) {
        std::fs::write(path, b"x").unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - age).unwrap();
    }

    #[test]
    fn only_old_files_of_other_runs_are_offered_for_recovery() {
        let dir = std::env::temp_dir().join(format!("firefly-recovery-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = SystemTime::now();
        touch(&dir.join("100-1.hwpx"), Duration::from_secs(1000));
        touch(&dir.join("200-1.hwpx"), Duration::from_secs(10));
        assert!(stale_recovery_in(&dir, "100-", now).is_none());
        touch(&dir.join("300-1.hwpx"), Duration::from_secs(5000));
        touch(&dir.join("400-1.hwpx"), Duration::from_secs(900));
        std::fs::write(dir.join("400-1.txt"), "C:\\문서\\보고서.hwpx\n").unwrap();
        let (file, original) = stale_recovery_in(&dir, "100-", now).unwrap();
        assert!(file.ends_with("400-1.hwpx"), "{file:?}");
        assert_eq!(original, Some(PathBuf::from("C:\\문서\\보고서.hwpx")));
        remove_recovery(&file);
        assert!(!file.exists() && !file.with_extension("txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_saved_recovery_file_reads_back_as_the_same_text() {
        let mut ed = firefly_model::Editor::new(Document::new());
        ed.insert_text("복구 시험 문서");
        let dir = std::env::temp_dir().join(format!("firefly-recovery-roundtrip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("1-1.hwpx");
        firefly_hwpx::write_file(&file, &ed.doc).unwrap();
        let doc = open_document(&file).unwrap();
        assert_eq!(doc.sections[0].paras[0].text(), "복구 시험 문서");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
