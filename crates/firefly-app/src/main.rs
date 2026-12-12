#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod clipimg;
mod eqbar;
mod filedlg;
mod find;
mod glyphs;
mod ime;
mod image;
mod menu;
mod metafile;
mod panel;
mod pdf;
mod print;
mod sheet;
mod shapes;
mod ui;
mod widgets;
#[cfg(test)]
mod testfont;

use std::path::PathBuf;
use std::time::Instant;

use firefly_layout::FontSystem;
use firefly_model::Document;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--snapshot") {
        if let Err(e) = snapshot(&args[1..]) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let path = args.first().map(PathBuf::from);
    let (doc, path, error) = match &path {
        Some(p) => match app::open_document(p) {
            Ok(doc) => (doc, Some(p.clone()), None),
            Err(e) => (Document::new(), None, Some(e)),
        },
        None => (Document::new(), None, None),
    };
    let mut ui = ui::Ui::new(doc, FontSystem::new());
    if let Some(e) = error {
        ui.message = Some((e, true));
    }
    if let Err(e) = app::run(ui, path) {
        eprintln!("창을 열 수 없습니다: {e}");
        std::process::exit(1);
    }
}

fn snapshot(args: &[String]) -> Result<(), String> {
    let out = args.first().ok_or("출력 파일을 지정하세요")?;
    let (mut w, mut h, mut zoom, mut scale) = (1200usize, 900usize, 1.0f32, 1.0f32);
    let mut text = String::new();
    let mut styled: Option<String> = None;
    let (mut columns, mut column_line): (Option<u8>, bool) = (None, false);
    let mut home = false;
    let mut open = None;
    let mut save = None;
    let mut scroll = 0.0f32;
    let mut popup = None;
    let (mut header, mut footer, mut footnote) = (None, None, None);
    let (mut pagenum, mut esc) = (false, false);
    let (mut table, mut cells): (Option<(u16, u16)>, Option<String>) = (None, None);
    let mut table_ops = Vec::new();
    let (mut pictures, mut select_picture, mut picture_ops) = (Vec::new(), false, Vec::new());
    let (mut shapes, mut drawing_ops, mut select_drawing): (Vec<(String, Vec<String>)>, Vec<String>, bool) =
        (Vec::new(), Vec::new(), false);
    let (mut find, mut replace, mut find_next, mut replace_all) = (None, None, 0usize, false);
    let (mut menu, mut sheet): (Option<usize>, Option<String>) = (None, None);
    let mut pdf: Option<PathBuf> = None;
    let (mut equations, mut eq_bar): (Vec<(String, String)>, Option<String>) = (Vec::new(), None);
    let mut caption: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        let mut value = || {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{flag} 값이 없습니다"))
        };
        match flag {
            "--size" => {
                let v = value()?;
                let (a, b) = v.split_once('x').ok_or("--size 너비x높이")?;
                w = a.parse().map_err(|_| "--size 너비x높이")?;
                h = b.parse().map_err(|_| "--size 너비x높이")?;
            }
            "--zoom" => zoom = value()?.parse().map_err(|_| "--zoom 숫자")?,
            "--scale" => scale = value()?.parse().map_err(|_| "--scale 숫자")?,
            "--text" => text = value()?.replace("\\n", "\n").replace("\\t", "\t"),
            "--text-file" => {
                let s = std::fs::read_to_string(value()?).map_err(|e| e.to_string())?;
                text = s.trim_start_matches('\u{FEFF}').replace("\r\n", "\n");
            }
            "--styled" => styled = Some(value()?),
            "--columns" => columns = Some(value()?.parse().map_err(|_| "--columns 단 수")?),
            "--column-line" => column_line = true,
            "--open" => open = Some(PathBuf::from(value()?)),
            "--save" => save = Some(PathBuf::from(value()?)),
            "--scroll" => scroll = value()?.parse().map_err(|_| "--scroll 숫자")?,
            "--popup" => popup = Some(value()?),
            "--header" => header = Some(value()?),
            "--footer" => footer = Some(value()?),
            "--footnote" => footnote = Some(value()?),
            "--pagenum" => pagenum = true,
            "--table" => {
                let v = value()?;
                let (a, b) = v.split_once('x').ok_or("--table 줄x칸")?;
                table = Some((a.parse().map_err(|_| "--table 줄x칸")?, b.parse().map_err(|_| "--table 줄x칸")?));
            }
            "--cells" => cells = Some(value()?),
            "--table-op" => table_ops.extend(value()?.split(',').map(str::to_string)),
            "--picture" => pictures.push(PathBuf::from(value()?)),
            "--select-picture" => select_picture = true,
            "--picture-op" => picture_ops.extend(value()?.split(',').map(str::to_string)),
            "--shape" => shapes.push((value()?, Vec::new())),
            "--drawing-op" => {
                let ops = value()?.split(',').map(str::to_string).collect::<Vec<_>>();
                match shapes.last_mut() {
                    Some((_, o)) => o.extend(ops),
                    None => drawing_ops.extend(ops),
                }
            }
            "--select-drawing" => select_drawing = true,
            "--menu" => menu = Some(value()?.parse().map_err(|_| "--menu 번호(0부터)")?),
            "--sheet" => sheet = Some(value()?),
            "--pdf" => pdf = Some(PathBuf::from(value()?)),
            "--equation" => {
                let v = value()?;
                let (pre, s) = v.split_once('|').map_or((String::new(), v.clone()), |(a, b)| (a.to_string(), b.to_string()));
                equations.push((pre, s));
            }
            "--eq-bar" => eq_bar = Some(value()?),
            "--caption" => caption = Some(value()?),
            "--find" => find = Some(value()?),
            "--replace" => replace = Some(value()?),
            "--find-next" => find_next = value()?.parse().map_err(|_| "--find-next 숫자")?,
            "--replace-all" => replace_all = true,
            "--esc" => esc = true,
            "--home" => home = true,
            other => return Err(format!("알 수 없는 옵션: {other}")),
        }
        i += 1;
    }

    let t = Instant::now();
    let fonts = FontSystem::new();
    let face_count = fonts.face_count();
    let t_fonts = t.elapsed();

    let t = Instant::now();
    let doc = match &open {
        Some(p) => app::open_document(p)?,
        None => Document::new(),
    };
    let t_open = t.elapsed();

    let mut ui = ui::Ui::new(doc, fonts);
    ui.set_viewport(w as u32, h as u32, scale);
    ui.set_zoom(zoom, None);
    let t = Instant::now();
    if !text.is_empty() {
        ui.type_text(&text);
    }
    if let Some(s) = &styled {
        for (k, item) in s.split('|').enumerate() {
            let (name, body) = item.split_once(':').ok_or("--styled 스타일:글|스타일:글")?;
            if k > 0 {
                ui.type_text("\n");
            }
            let id = ui.editor.doc.styles.iter().position(|st| st.name == name || st.eng_name == name).ok_or("--styled 스타일 이름")?;
            ui.editor.apply_style(id as u16);
            ui.type_text(body);
        }
    }
    if let Some(n) = columns {
        ui.set_section_columns(n);
    }
    if column_line {
        ui.toggle_column_line();
    }
    if home {
        ui.home(true, false);
    }
    if let Some((r, c)) = table {
        ui.insert_table(r, c);
    }
    if let Some(cs) = &cells {
        for (k, t) in cs.split('|').enumerate() {
            if k > 0 {
                ui.tab(false);
            }
            ui.type_text(t);
        }
    }
    for op in &table_ops {
        use ui::TableOp;
        match op.as_str() {
            "lines-all" => ui.table_op(TableOp::LinesAll),
            "lines-bold" => ui.table_op(TableOp::LinesOuterBold),
            "lines-none" => ui.table_op(TableOp::LinesNone),
            "fill-none" => ui.fill_cells(None),
            "block" => {
                ui.cell_block();
            }
            "arrow-left" | "arrow-right" | "arrow-up" | "arrow-down" | "size-left" | "size-right" | "size-up" | "size-down"
            | "cell-left" | "cell-right" | "cell-up" | "cell-down" => {
                let (dx, dy) = match &op[op.len() - 2..] {
                    "ft" => (-1, 0),
                    "ht" => (1, 0),
                    "up" => (0, -1),
                    _ => (0, 1),
                };
                if op.starts_with("arrow") {
                    ui.block_arrow(dy, dx);
                } else if op.starts_with("cell") {
                    ui.resize_cells_only(dx, dy);
                } else {
                    ui.resize_cells_by_key(dx, dy);
                }
            }
            other => {
                let k: usize = other.strip_prefix("fill:").and_then(|n| n.parse().ok()).ok_or("--table-op 값")?;
                ui.fill_cells(Some(firefly_model::Color(*widgets::PALETTE.get(k).ok_or("--table-op 색 번호")?)));
            }
        }
    }
    for p in &pictures {
        ui.insert_picture(std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?);
    }
    if select_picture {
        ui.select_picture_before_caret();
    }
    for op in &picture_ops {
        use ui::PicOp;
        ui.picture_op(match op.as_str() {
            "aschar" => PicOp::AsChar,
            "wrap" => PicOp::Wrap,
            "flow" => PicOp::Flow,
            "original" => PicOp::Original,
            "fit" => PicOp::FitWidth,
            "uncrop" => PicOp::Uncrop,
            "delete" => PicOp::Delete,
            "rotr" => PicOp::RotateRight,
            "rotl" => PicOp::RotateLeft,
            "fliph" => PicOp::FlipH,
            "flipv" => PicOp::FlipV,
            "gray" => PicOp::Effect(firefly_model::PicEffect::Gray),
            "bw" => PicOp::Effect(firefly_model::PicEffect::BlackWhite),
            "bright" => PicOp::Brighter,
            "dark" => PicOp::Darker,
            "reset" => PicOp::ResetLook,
            c if c.starts_with("crop:") => {
                let v: Vec<i32> = c[5..].split(':').filter_map(|n| n.parse().ok()).collect();
                PicOp::Crop(v.try_into().map_err(|_| "--picture-op crop:좌:상:우:하")?)
            }
            _ => return Err("--picture-op aschar|wrap|original|fit|uncrop|crop:l:t:r:b|rotr|rotl|fliph|flipv|gray|bw|bright|dark|reset|delete".into()),
        });
    }
    if let Some(c) = &caption {
        use firefly_model::CaptionSide;
        let (body, side) = c.rsplit_once(':').filter(|(_, s)| matches!(*s, "top" | "bottom" | "left" | "right")).unwrap_or((c.as_str(), ""));
        ui.caption_op(ui::CaptionOp::Insert);
        ui.type_text(body);
        let side = match side {
            "top" => Some(CaptionSide::Top),
            "left" => Some(CaptionSide::Left),
            "right" => Some(CaptionSide::Right),
            "bottom" => Some(CaptionSide::Bottom),
            _ => None,
        };
        if let Some(s) = side {
            ui.caption_op(ui::CaptionOp::Side(s));
        }
    }
    let run_ops = |ui: &mut ui::Ui, ops: &[String]| -> Result<(), String> {
        use ui::DrawOp;
        for op in ops {
            let color = |s: &str| s.parse::<usize>().ok().and_then(|k| widgets::PALETTE.get(k)).map(|&c| firefly_model::Color(c));
            let op = match op.as_str() {
                "nofill" => DrawOp::NoFill,
                "thin" => DrawOp::LineThin,
                "thick" => DrawOp::LineThick,
                "dash" => DrawOp::LineDash,
                "noline" => DrawOp::NoLine,
                "arrow-end" => DrawOp::ArrowEnd,
                "arrow-both" => DrawOp::ArrowBoth,
                "arrow-none" => DrawOp::ArrowNone,
                "addtext" => DrawOp::AddText,
                "aschar" => DrawOp::AsChar,
                "front" => DrawOp::InFront,
                "behind" => DrawOp::Behind,
                "topbottom" => DrawOp::TopBottom,
                "square" => DrawOp::Square,
                "flow" => DrawOp::Flow,
                "tofront" => DrawOp::ToFront,
                "toback" => DrawOp::ToBack,
                "delete" => DrawOp::Delete,
                o if o.starts_with("fill:") => DrawOp::SetFillColor(color(&o[5..]).ok_or("--drawing-op fill:색 번호")?),
                o if o.starts_with("line:") => DrawOp::SetLineColor(color(&o[5..]).ok_or("--drawing-op line:색 번호")?),
                "rotr" => DrawOp::Turn(firefly_model::Turn::Right),
                "rotl" => DrawOp::Turn(firefly_model::Turn::Left),
                "fliph" => DrawOp::Turn(firefly_model::Turn::FlipH),
                "flipv" => DrawOp::Turn(firefly_model::Turn::FlipV),
                "shadow" => DrawOp::Shadow,
                o if o.starts_with("nudge:") => {
                    let v: Vec<i32> = o[6..].split(':').filter_map(|n| n.parse().ok()).collect();
                    let [dx, dy] = v[..] else { return Err("--drawing-op nudge:가로:세로".into()) };
                    DrawOp::Nudge(dx, dy)
                }
                _ => return Err("--drawing-op fill:N|line:N|nofill|thin|thick|dash|noline|arrow-end|arrow-both|arrow-none|addtext|aschar|front|behind|topbottom|square|tofront|toback|delete".into()),
            };
            if ui.selected_drawing().is_none() {
                ui.escape();
            }
            ui.drawing_op(op);
        }
        Ok(())
    };
    for (spec, ops) in &shapes {
        use firefly_model::{ShapeKind, mm};
        let mut parts = spec.splitn(3, ':');
        let kind = match parts.next().unwrap_or("") {
            "rect" => ShapeKind::Rect,
            "roundrect" => ShapeKind::RoundRect,
            "ellipse" => ShapeKind::Ellipse,
            "line" => ShapeKind::Line,
            "arrow" => ShapeKind::Arrow,
            "textbox" => ShapeKind::TextBox,
            _ => return Err("--shape rect|roundrect|ellipse|line|arrow|textbox:x,y,w,h[:글]".into()),
        };
        let v: Vec<f32> = parts.next().unwrap_or("").split(',').filter_map(|n| n.parse().ok()).collect();
        let [x, y, sw, sh] = v[..] else { return Err("--shape 모양:x,y,w,h (mm)".into()) };
        let r = firefly_layout::Rect { x: mm(x) as f32, y: mm(y) as f32, w: mm(sw) as f32, h: mm(sh) as f32 };
        ui.insert_shape(kind, 0, r, false);
        if let Some(t) = parts.next() {
            ui.type_text(t);
        }
        run_ops(&mut ui, ops)?;
    }
    if select_drawing {
        ui.select_first_drawing();
    }
    run_ops(&mut ui, &drawing_ops)?;
    let parts = [(false, &header), (true, &footer)];
    for (i, (footer, t)) in parts.iter().enumerate() {
        if let Some(t) = t {
            ui.edit_header_footer(*footer, Some(0), None, None);
            ui.type_text(t);
            if parts[i + 1..].iter().any(|(_, t)| t.is_some()) || footnote.is_some() {
                ui.escape();
            }
        }
    }
    if let Some(t) = &footnote {
        ui.insert_footnote();
        ui.type_text(t);
    }
    if pagenum {
        ui.add_page_number();
    }
    for (pre, script) in &equations {
        if !pre.is_empty() {
            ui.type_text(&pre.replace("\\n", "\n"));
        }
        ui.eq_open();
        ui.eq_type(script);
        ui.eq_commit();
    }
    if let Some(s) = &eq_bar {
        ui.eq_open();
        ui.eq_key(find::FindKey::SelectAll, false);
        ui.eq_type(s);
    }
    if esc {
        ui.escape();
    }
    if let Some(q) = &find {
        ui.find_open(replace.is_some());
        ui.find_type(q);
        for _ in 0..find_next {
            ui.find_next(1);
        }
        if let Some(r) = &replace {
            ui.find_switch_field();
            ui.find_type(r);
            if replace_all {
                ui.find_replace_all();
            }
        }
    }
    if scroll != 0.0 {
        ui.scroll_by_px(scroll);
    }
    if let Some(kind) = sheet.as_deref() {
        ui.toggle_sheet(if kind == "char" { sheet::SheetKind::Char } else { sheet::SheetKind::Para });
    }
    if let Some(n) = menu {
        ui.menu_open_first();
        for _ in 0..n {
            ui.menu_key(ui::MenuKey::Right);
        }
    }
    let t_layout = t.elapsed();
    if let Some(kind) = popup.as_deref() {
        use widgets::Cmd;
        let cmd = match kind {
            "font" => Cmd::Font,
            "size" => Cmd::Size,
            "spacing" => Cmd::Spacing,
            "page" => Cmd::Page,
            "table" => Cmd::Table,
            "more" => Cmd::More,
            "picture" => Cmd::Picture,
            "style" => Cmd::Style,
            _ => Cmd::Color,
        };
        if kind == "cellcolors" {
            ui.table_op(ui::TableOp::Fill);
        } else {
            ui.exec(cmd);
        }
    }

    let mut px = vec![0u32; w * h];
    let t = Instant::now();
    ui.render(&mut canvas::Canvas::new(&mut px, w, h));
    let t_first = t.elapsed();
    let mut shot = px.clone();

    let sel = ui.editor.selection();
    let t = Instant::now();
    if sel.anchor == sel.focus {
        ui.type_text("가");
        ui.render(&mut canvas::Canvas::new(&mut px, w, h));
    }
    let t_key = t.elapsed();
    if sel.anchor == sel.focus {
        ui.backspace(false);
        ui.render(&mut canvas::Canvas::new(&mut px, w, h));
    }

    if let Some(p) = &pdf {
        let t = Instant::now();
        let bytes = app::pdf_bytes(&mut ui, "문서");
        std::fs::write(p, &bytes).map_err(|e| e.to_string())?;
        eprintln!("PDF {}쪽 {:.1}MB {:.1?}", ui.page_count(), bytes.len() as f32 / 1048576.0, t.elapsed());
    }
    if let Some(p) = &save {
        let t = Instant::now();
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("hwp")) {
            firefly_hwp::write_file(p, &ui.editor.doc).map_err(|e| e.to_string())?;
        } else {
            firefly_hwpx::write_file(p, &ui.editor.doc).map_err(|e| e.to_string())?;
        }
        eprintln!("저장 {:.1?}", t.elapsed());
    }

    let rgba = canvas::Canvas::new(&mut shot, w, h).to_rgba();
    let size = tiny_skia::IntSize::from_wh(w as u32, h as u32).ok_or("크기가 잘못되었습니다")?;
    let pixmap = tiny_skia::Pixmap::from_vec(rgba, size).ok_or("이미지를 만들 수 없습니다")?;
    pixmap.save_png(out).map_err(|e| e.to_string())?;
    eprintln!(
        "글꼴 {face_count}개 읽기 {t_fonts:.1?} | 문서 읽기 {t_open:.1?} | 처음 배치 {t_layout:.1?} | 처음 그리기 {t_first:.1?} | 한 글자 입력→다시 그리기 {t_key:.1?}"
    );
    Ok(())
}
