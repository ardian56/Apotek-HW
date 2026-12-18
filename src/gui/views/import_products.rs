use super::components::*;
use crate::{
    db::{self, NewProductInput},
    gui::theme::AppTheme as T,
    services,
};
use fltk::{
    enums::{Align, Event, Key},
    misc::Progress,
    prelude::*,
    window::Window,
};
use mysql::Pool;
use std::{cell::RefCell, rc::Rc};

enum ImportMessage {
    Progress(usize, usize),
    Finished(Result<usize, String>),
}

pub fn show(pool: Pool, operator: i32, updated: impl FnMut() + 'static) {
    let mut win = Window::default()
        .with_size(640, 340)
        .with_label("Impor obat baru");
    win.set_color(T::BG_APP);
    text(24, 20, 592, 30, "Impor obat baru", 22, true);
    let mut explanation = text(
        24,
        60,
        592,
        38,
        "Hanya menambah obat baru. Kode yang sudah terdaftar membatalkan seluruh impor. Edit obat lewat master; stok masuk lewat pembelian.",
        12,
        false,
    );
    explanation.set_align(Align::Left | Align::Inside | Align::Wrap);
    let mut template = button(24, 116, 228, "Unduh template Excel", false);
    let mut file = button(268, 116, 164, "Pilih file Excel", false);
    let mut start = button(448, 116, 168, "Impor baru [F3]", true);
    let mut caption = text(24, 166, 592, 26, "Belum ada berkas dipilih", 12, false);
    let mut progress = Progress::new(24, 210, 592, 28, None);
    progress.set_minimum(0.0);
    progress.set_maximum(100.0);
    progress.set_value(0.0);
    progress.set_selection_color(T::PRIMARY);
    let mut status = text(24, 258, 592, 48, "", 12, false);
    status.set_align(Align::Left | Align::Inside | Align::Wrap);
    let path = Rc::new(RefCell::new(None::<std::path::PathBuf>));
    let mut st = status.clone();
    template.set_callback(move |_| {
        if let Some(path) = save_path("Template impor obat", "Excel\t*.xlsx") {
            match services::export_products_to_excel(&[], path) {
                Ok(()) => st.set_label("Template disimpan. Isi barcode sebagai teks Excel."),
                Err(e) => st.set_label(&e),
            }
        }
    });
    let p = path.clone();
    file.set_callback(move |_| {
        let mut chooser =
            fltk::dialog::NativeFileChooser::new(fltk::dialog::FileDialogType::BrowseFile);
        chooser.set_filter("Excel\t*.{xlsx,xls}");
        chooser.show();
        let file = chooser.filename();
        if !file.as_os_str().is_empty() {
            caption.set_label(&file.to_string_lossy());
            *p.borrow_mut() = Some(file);
        }
    });
    let updated = Rc::new(RefCell::new(updated));
    let mut file_key = file.clone();
    let mut template_key = template.clone();
    let w = win.clone();
    start.set_callback(move |button| {
        let Some(path) = path.borrow().clone() else {
            status.set_label("Pilih file Excel terlebih dahulu");
            return;
        };
        button.deactivate();
        file.deactivate();
        template.deactivate();
        let mut modal = w.clone();
        modal.set_callback(|_| {});
        let (tx, rx) = std::sync::mpsc::channel();
        let p = pool.clone();
        status.set_label("Membaca berkas Excel...");
        progress.set_value(0.0);
        progress.set_label("0%");
        std::thread::spawn(move || {
            let result = services::import_products_from_excel(path).and_then(|rows| {
                if rows.is_empty() {
                    return Err("Berkas tidak berisi obat".into());
                }
                Ok(rows
                    .into_iter()
                    .map(|r| {
                        let mut units = vec![(r.base_unit.clone(), 1, r.sell_price)];
                        if !r.purchase_unit.eq_ignore_ascii_case(&r.base_unit) {
                            units.push((
                                r.purchase_unit.clone(),
                                r.purchase_conversion,
                                r.sell_price * r.purchase_conversion as f64,
                            ));
                        }
                        NewProductInput {
                            code: r.code,
                            name: r.name,
                            category: r.category,
                            supplier_id: None,
                            base_unit: r.base_unit,
                            purchase_unit: r.purchase_unit,
                            min_stock: r.min_stock,
                            buy_price: r.buy_price,
                            units,
                            batch_no: String::new(),
                            expired_date: None,
                            initial_stock: 0,
                        }
                    })
                    .collect::<Vec<_>>())
            });
            let result = result.and_then(|inputs| {
                let count = inputs.len();
                let sender = tx.clone();
                db::import_product_inputs_progress_for_operator(&p, &inputs, operator, move |n| {
                    let _ = sender.send(ImportMessage::Progress(n, count));
                })
                .map(|_| count)
                .map_err(|e| e.to_string())
            });
            let _ = tx.send(ImportMessage::Finished(result));
        });
        let mut progress = progress.clone();
        let mut status = status.clone();
        let mut w = w.clone();
        let mut button = button.clone();
        let mut file = file.clone();
        let mut template = template.clone();
        // One timer keeps the native event loop responsive while the transaction imports rows.
        let updated = updated.clone();
        let done = Rc::new(RefCell::new(false));
        let completed = done.clone();
        fltk::app::add_timeout3(0.05, move |handle| {
            loop {
                let message = match rx.try_recv() {
                    Ok(message) => message,
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if !*completed.borrow() {
                            progress.set_value(0.0);
                            progress.set_label("0%");
                            status.set_label(
                                "Proses impor terhenti. Periksa data sebelum mencoba ulang.",
                            );
                            *completed.borrow_mut() = true;
                        }
                        break;
                    }
                };
                match message {
                    ImportMessage::Progress(n, count) => {
                        progress.set_value(n as f64 / count as f64 * 100.0);
                        progress.set_label(&format!("{:.0}%", n as f64 / count as f64 * 100.0));
                        status.set_label(&format!(
                            "{n}/{count} baris diproses. Menunggu transaksi selesai."
                        ));
                    }
                    ImportMessage::Finished(Ok(count)) => {
                        progress.set_value(100.0);
                        progress.set_label("100%");
                        status.set_label(&format!("{count} obat diimpor"));
                        (updated.borrow_mut())();
                        *completed.borrow_mut() = true;
                    }
                    ImportMessage::Finished(Err(e)) => {
                        progress.set_value(0.0);
                        progress.set_label("0%");
                        status.set_label(&format!("Impor dibatalkan: {e}"));
                        *completed.borrow_mut() = true;
                    }
                }
            }
            if *completed.borrow() {
                w.set_callback(close_modal);
                button.activate();
                file.activate();
                template.activate();
            } else {
                fltk::app::repeat_timeout3(0.05, handle);
            }
        });
    });
    let mut start_key = start.clone();
    let mut initial = file_key.clone();
    win.handle(move |window, event| {
        if !matches!(event, Event::KeyDown | Event::Shortcut) {
            return false;
        }
        match fltk::app::event_key() {
            Key::Escape => {
                if start_key.active_r() {
                    close_modal(window);
                }
                true
            }
            Key::F3 if start_key.active_r() => {
                start_key.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if event == Event::KeyDown => {
                if start_key.has_focus() && start_key.active_r() {
                    start_key.do_callback();
                } else if file_key.has_focus() && file_key.active_r() {
                    file_key.do_callback();
                } else if template_key.has_focus() && template_key.active_r() {
                    template_key.do_callback();
                } else {
                    return false;
                }
                true
            }
            _ => false,
        }
    });
    win.end();
    win.make_modal(true);
    win.set_callback(close_modal);
    win.show();
    let _ = initial.take_focus();
}
