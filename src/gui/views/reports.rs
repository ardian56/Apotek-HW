use super::components::*;
use crate::{
    db::operations::{self, ReportKind},
    gui::theme::AppTheme as T,
    models::User,
};
use fltk::{
    button::{Button, CheckButton},
    enums::{CallbackTrigger, Event, FrameType, Key, Shortcut},
    frame::Frame,
    menu::{Choice, MenuButton, MenuFlag},
    prelude::*,
    window::Window,
};
use mysql::Pool;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const PAGE_SIZE: usize = 100;
const EXPORT_LIMIT: usize = 100_000;

#[derive(Clone)]
struct ReportRequest {
    kind: ReportKind,
    from: String,
    to: String,
    filter: operations::ReportFilter,
    count: usize,
}

fn visible_rows(kind: ReportKind, rows: Vec<Vec<String>>) -> Vec<Vec<String>> {
    let doctor = kind.headers().iter().position(|h| *h == "Dokter");
    rows.into_iter()
        .map(|mut row| {
            if let Some(column) = doctor {
                if column < row.len() {
                    row.remove(column);
                }
            }
            row
        })
        .collect()
}

fn complete_report(
    pool: Option<&Pool>,
    request: &ReportRequest,
) -> Result<(Vec<Vec<String>>, bool), String> {
    if request.count > EXPORT_LIMIT && fltk::dialog::choice2_default(
        &format!("Ada {} hasil. Cetak/ekspor dibatasi {} baris pertama. Persempit filter untuk mengambil seluruh hasil.", request.count, EXPORT_LIMIT),
        "Batal", "Lanjutkan", "",
    ) != Some(1) { return Err("Cetak/ekspor dibatalkan; persempit filter laporan.".into()); }
    let mut rows = Vec::new();
    let mut filter = request.filter.clone();
    filter.page = 0;
    let mut capped = request.count > EXPORT_LIMIT;
    loop {
        let (page, count) =
            operations::report_page(pool, request.kind, &request.from, &request.to, &filter)?;
        capped |= count > EXPORT_LIMIT;
        let fetched = page.len();
        rows.extend(page.into_iter().take(EXPORT_LIMIT - rows.len()));
        if rows.len() >= EXPORT_LIMIT || fetched < PAGE_SIZE || rows.len() >= count {
            break;
        }
        filter.page += 1;
    }
    Ok((visible_rows(request.kind, rows), capped))
}

fn report_description(request: &ReportRequest, capped: bool, rows: usize) -> String {
    let period = if request.filter.all_dates {
        if request.kind == ReportKind::Returns {
            "Seluruh riwayat retur".into()
        } else {
            "Seluruh tagihan belum lunas".into()
        }
    } else {
        format!("{} – {}", request.from, request.to)
    };
    format!(
        "{period} · {} hasil{}{}",
        rows,
        if request.filter.search.trim().is_empty() {
            String::new()
        } else {
            format!(" · pencarian: {}", request.filter.search)
        },
        if capped {
            format!(" · TERPOTONG: maksimum {EXPORT_LIMIT} baris; persempit filter")
        } else {
            String::new()
        }
    )
}

fn invoice_dialog(pool: Option<&Pool>, kind: ReportKind, id: i32) -> Result<(), String> {
    let (_, data) = operations::view_invoice(pool, kind, id)?;
    let mut win = Window::default()
        .with_size(1040, 460)
        .with_label("Lihat faktur");
    win.set_color(T::BG_APP);
    text(
        24,
        18,
        992,
        30,
        &format!("Faktur {}", data.invoice),
        20,
        true,
    );
    text(
        24,
        56,
        992,
        28,
        &format!("{} · {} · {}", data.date, data.party, data.payment),
        13,
        false,
    );
    text(
        24,
        88,
        992,
        32,
        &format!(
            "Total {} · potongan {} · pajak {}% · diterima {} · kembalian {}{}",
            rupiah(data.total),
            rupiah(data.discount),
            number(data.tax_percent),
            rupiah(data.received),
            rupiah(data.change),
            if data.returned { " · Diretur" } else { "" }
        ),
        14,
        true,
    );
    let mut items = Grid::new(
        24,
        136,
        992,
        246,
        &[
            "Kode",
            "Obat",
            "Qty",
            "Satuan",
            "Harga (Rp)",
            "Diskon (Rp)",
            "Subtotal (Rp)",
            "Qty dasar",
            "Batch",
        ],
    );
    items.set(data.items);
    let mut close = button(824, 402, 192, "Tutup [Esc]", false);
    let mut window = win.clone();
    close.set_callback(move |_| window.hide());
    win.handle(move |window, event| {
        if event == Event::KeyDown
            && (fltk::app::event_key() == Key::Escape
                || (matches!(fltk::app::event_key(), Key::Enter | Key::KPEnter)
                    && close.has_focus()))
        {
            window.hide();
            return true;
        }
        false
    });
    win.end();
    win.make_modal(true);
    win.set_callback(|w| w.hide());
    win.show();
    let _ = items.table.take_focus();
    while win.shown() {
        fltk::app::wait();
    }
    fltk::app::delete_widget(win);
    Ok(())
}

fn return_dialog(pool: &Pool, sale: bool, id: i32, operator: i32) -> Result<bool, String> {
    let data = operations::invoice_details(pool, sale, id)?;
    if data.returned {
        return Err("Faktur sudah diretur.".into());
    }
    let refundable = (data.received - data.change).max(0.0).min(data.total);
    let mut win = Window::default()
        .with_size(660, 470)
        .with_label("Retur seluruh faktur");
    win.set_color(T::BG_APP);
    text(
        24,
        18,
        612,
        30,
        &format!("Retur seluruh faktur {}", data.invoice),
        20,
        true,
    );
    text(
        24,
        54,
        612,
        42,
        &format!(
            "{} · total {} · uang yang dapat dikembalikan {}",
            data.party,
            rupiah(data.total),
            rupiah(refundable)
        ),
        13,
        false,
    );
    text(
        24,
        110,
        276,
        18,
        if sale {
            "Kondisi barang diterima"
        } else {
            "Stok asal yang dikirim"
        },
        12,
        false,
    );
    let mut condition = Choice::new(24, 134, 276, 34, None);
    style_choice(&mut condition);
    condition.add_choice(if sale {
        "Pilih kondisi|Layak jual|Rusak / karantina"
    } else {
        "Pilih stok asal|Biasa / layak jual|Rusak / karantina"
    });
    condition.set_value(0);
    let mut amount = money_input(
        324,
        110,
        312,
        if sale {
            "Refund dibayar sekarang (Rp)"
        } else {
            "Refund diterima sekarang (Rp)"
        },
        "0",
    );
    let reason = input(24, 190, 612, "Alasan retur", "");
    let summary = text(24, 266, 612, 72, "", 13, true);
    let status = text(24, 344, 612, 36, "", 12, false);
    let mut cancel = button(24, 408, 160, "Batal [Esc]", false);
    let mut save = button(428, 408, 208, "Simpan retur [F3]", true);
    let update = {
        let condition = condition.clone();
        let amount = amount.clone();
        let mut summary = summary.clone();
        move || {
            let message = match money_value(&amount.value()) {
                Ok(value) if value <= refundable => format!(
                    "{} {} sekarang; sisa refund {}.\n{}",
                    if sale {
                        "Kas keluar"
                    } else {
                        "Kas masuk diterima"
                    },
                    rupiah(value),
                    rupiah(refundable - value),
                    match (sale, condition.value()) {
                        (true, 1) => "Seluruh barang kembali ke stok layak jual.",
                        (true, 2) => "Barang rusak masuk stok karantina dan tidak dapat dijual.",
                        (false, 1) => "Seluruh barang dikeluarkan dari stok biasa batch asal.",
                        (false, 2) => "Seluruh barang dikeluarkan dari stok karantina batch asal.",
                        _ => "Pilih kondisi / stok asal sebelum menyimpan.",
                    }
                ),
                Ok(_) => "Refund sekarang melebihi uang yang dapat dikembalikan.".into(),
                Err(e) => e,
            };
            summary.set_label(&message);
        }
    };
    let mut update_amount = update.clone();
    amount.set_trigger(CallbackTrigger::Changed);
    amount.set_callback(move |_| update_amount());
    let mut update_condition = update.clone();
    condition.set_callback(move |_| update_condition());
    let saved = Rc::new(Cell::new(false));
    let done = saved.clone();
    let value = amount.clone();
    let condition_value = condition.clone();
    let why = reason.clone();
    let mut status = status.clone();
    let pool = pool.clone();
    let mut window = win.clone();
    save.set_callback(move |_| {
        if done.get() {
            return;
        }
        let result = (|| {
            if condition_value.value() == 0 {
                return Err("Pilih kondisi / stok asal Biasa atau Rusak-karantina.".to_string());
            }
            let refund_now = money_value(&value.value())?;
            if refund_now > refundable {
                return Err("Refund sekarang melebihi uang yang dapat dikembalikan.".into());
            }
            operations::return_invoice_with_options(
                &pool,
                sale,
                id,
                &why.value(),
                operator,
                operations::ReturnOptions {
                    restock: condition_value.value() == 1,
                    refund_now,
                },
            )
        })();
        match result {
            Ok(()) => {
                done.set(true);
                window.hide();
            }
            Err(e) => status.set_label(&e),
        }
    });
    let mut window = win.clone();
    cancel.set_callback(move |_| window.hide());
    let mut next_reason = reason.clone();
    win.handle(move |window, event| {
        if event != Event::KeyDown {
            return false;
        }
        match fltk::app::event_key() {
            Key::Escape => {
                window.hide();
                true
            }
            Key::F3 => {
                save.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if amount.has_focus() => {
                focus_input(&mut next_reason);
                true
            }
            Key::Enter | Key::KPEnter if reason.has_focus() => {
                save.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if save.has_focus() => {
                save.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if cancel.has_focus() => {
                cancel.do_callback();
                true
            }
            _ => false,
        }
    });
    let mut update = update;
    update();
    win.end();
    win.make_modal(true);
    win.set_callback(|w| w.hide());
    win.show();
    let _ = condition.take_focus();
    while win.shown() {
        fltk::app::wait();
    }
    fltk::app::delete_widget(win);
    Ok(saved.get())
}

fn refund_dialog(pool: &Pool, row: &[String], operator: i32) -> Result<bool, String> {
    let id = row
        .first()
        .and_then(|v| v.parse::<i32>().ok())
        .ok_or("Retur tidak valid")?;
    let due = row
        .get(7)
        .and_then(|v| v.parse::<f64>().ok())
        .ok_or("Sisa refund tidak tersedia")?;
    if due <= 0.0 {
        return Err("Refund retur sudah selesai.".into());
    }
    let outgoing = row.get(1).map(String::as_str) == Some("PENJUALAN");
    let invoice = row.get(2).cloned().unwrap_or_default();
    let mut win = Window::default()
        .with_size(580, 300)
        .with_label("Selesaikan refund retur");
    win.set_color(T::BG_APP);
    text(
        24,
        18,
        532,
        30,
        &format!("Refund retur {invoice}"),
        20,
        true,
    );
    text(
        24,
        54,
        532,
        42,
        &format!(
            "Sisa {}. Catat hanya uang yang {} sekarang.",
            rupiah(due),
            if outgoing {
                "dibayar kepada pelanggan"
            } else {
                "diterima dari suplier"
            }
        ),
        13,
        false,
    );
    let mut amount = money_input(24, 104, 220, "Nominal sekarang (Rp)", "0");
    let summary = text(
        264,
        104,
        292,
        58,
        if outgoing {
            "Kas akan berkurang sesuai nominal."
        } else {
            "Kas akan bertambah sesuai nominal diterima."
        },
        13,
        true,
    );
    let mut status = text(24, 174, 532, 36, "", 12, false);
    let mut cancel = button(24, 240, 152, "Batal [Esc]", false);
    let mut save = button(364, 240, 192, "Simpan refund [F3]", true);
    let value = amount.clone();
    let mut summary = summary.clone();
    amount.set_trigger(CallbackTrigger::Changed);
    amount.set_callback(move |_| {
        summary.set_label(&match money_value(&value.value()) {
            Ok(value) => format!(
                "{} {} sekarang.\nSisa setelah ini {}.",
                if outgoing {
                    "Kas keluar"
                } else {
                    "Kas masuk diterima"
                },
                rupiah(value),
                rupiah((due - value).max(0.0))
            ),
            Err(e) => e,
        });
    });
    let saved = Rc::new(Cell::new(false));
    let done = saved.clone();
    let value = amount.clone();
    let pool = pool.clone();
    let mut window = win.clone();
    save.set_callback(move |_| {
        if done.get() {
            return;
        }
        let result = money_value(&value.value()).and_then(|value| {
            if value <= 0.0 || value > due {
                return Err("Nominal harus lebih dari nol dan tidak melebihi sisa refund.".into());
            }
            operations::settle_return_refund(&pool, id, value, operator)
        });
        match result {
            Ok(()) => {
                done.set(true);
                window.hide();
            }
            Err(e) => status.set_label(&e),
        }
    });
    let mut window = win.clone();
    cancel.set_callback(move |_| window.hide());
    let focus = amount.clone();
    win.handle(move |window, event| {
        if event != Event::KeyDown {
            return false;
        }
        match fltk::app::event_key() {
            Key::Escape => {
                window.hide();
                true
            }
            Key::F3 => {
                save.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if focus.has_focus() || save.has_focus() => {
                save.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if cancel.has_focus() => {
                cancel.do_callback();
                true
            }
            _ => false,
        }
    });
    win.end();
    win.make_modal(true);
    win.set_callback(|w| w.hide());
    win.show();
    focus_input(&mut amount);
    while win.shown() {
        fltk::app::wait();
    }
    fltk::app::delete_widget(win);
    Ok(saved.get())
}

pub struct ReportsView {
    pub win: Window,
    pub add: Button,
}

fn financial(kind: ReportKind) -> bool {
    matches!(
        kind,
        ReportKind::Sales
            | ReportKind::Purchases
            | ReportKind::Receivables
            | ReportKind::Debts
            | ReportKind::Payments
            | ReportKind::Returns
    )
}

fn details(
    pool: &Option<Pool>,
    kind: ReportKind,
    list: &Grid,
    items: &mut Grid,
    title: &mut Frame,
    caption: &mut Frame,
) {
    let Some(row) = list.focused() else {
        items.set(vec![]);
        title.set_label("Rincian obat");
        caption.set_label("Pilih faktur pada daftar di atas.");
        return;
    };
    let result = operations::view_invoice(pool.as_ref(), kind, row[0].parse().unwrap_or(0));
    match result {
        Ok((sale, data)) => {
            title.set_label(&format!("Obat dalam faktur {}", data.invoice));
            let movement = if data.returned {
                "Faktur diretur".to_string()
            } else if sale {
                format!("Kembalian {}", rupiah(data.change))
            } else {
                "Stok masuk".to_string()
            };
            caption.set_label(&format!(
                "{} · {} · {} · {} · potongan {} · pajak {}%",
                data.date,
                data.party,
                if data.payment == "KREDIT" {
                    "Kredit"
                } else {
                    "Tunai"
                },
                movement,
                rupiah(data.discount),
                number(data.tax_percent),
            ));
            items.set(data.items);
        }
        Err(e) => {
            items.set(vec![]);
            caption.set_label(&format!("Rincian gagal dimuat: {e}"));
        }
    }
}

fn load(
    pool: &Option<Pool>,
    kind: ReportKind,
    from: &str,
    to: &str,
    filters: &operations::ReportFilter,
    grid: &mut Grid,
    status: &mut Frame,
) -> Result<usize, String> {
    let all_headers = kind.headers();
    let doctor_column = all_headers.iter().position(|h| *h == "Dokter");
    let headers = all_headers
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != doctor_column)
        .map(|(_, h)| *h)
        .collect::<Vec<_>>();
    grid.columns(&headers);
    if kind.headers().first() == Some(&"ID") {
        grid.table.set_col_width(0, 0);
        if matches!(
            kind,
            ReportKind::Sales | ReportKind::Purchases | ReportKind::Receivables | ReportKind::Debts
        ) {
            for (i, w) in [0, 218, 148, 244, 166, 166, 172].iter().enumerate() {
                grid.table
                    .set_col_width(i as i32, *w * grid.table.w() / 1144);
            }
        }
    }
    match operations::report_page(pool.as_ref(), kind, from, to, filters) {
        Ok((rows, count)) => {
            let filtered = visible_rows(kind, rows);
            status.set_label(&format!(
                "{}{} hasil cocok · menampilkan {}–{}. Cetak/ekspor mengambil seluruh hasil yang cocok.",
                if pool.is_none() { "Contoh · " } else { "" },
                count,
                if filtered.is_empty() { 0 } else { filters.page * PAGE_SIZE + 1 },
                filters.page * PAGE_SIZE + filtered.len(),
            ));
            grid.set(filtered);
            grid.select_first();
            Ok(count)
        }
        Err(e) => {
            grid.set(vec![]);
            status.set_label(&format!("Data gagal dimuat: {e}"));
            Err(e)
        }
    }
}

impl ReportsView {
    pub fn new(pool: Option<Pool>, user: User, kinds: Vec<ReportKind>) -> Self {
        let mut win = Window::new(0, 108, 1200, 612, None);
        win.set_color(T::BG_APP);
        let single = kinds.len() == 1;
        let title = if single {
            kinds[0].title()
        } else {
            "Laporan apotek"
        };
        page_header(
            title,
            if single {
                "Pilih faktur untuk melihat rincian obat."
            } else {
                "Pilih laporan dan periode yang ingin ditampilkan."
            },
        );
        let add = button(
            984,
            24,
            188,
            if kinds[0] == ReportKind::Purchases {
                "Tambah pembelian [F1]"
            } else if single && kinds[0] == ReportKind::Sales {
                "Tambah penjualan [F1]"
            } else {
                "Tambah penjualan"
            },
            true,
        );
        let mut add = add;
        if !single || !matches!(kinds[0], ReportKind::Sales | ReportKind::Purchases) {
            add.hide();
        }
        let mut kind = Choice::new(28, 112, 208, 34, None);
        style_choice(&mut kind);
        kind.set_text_size(14);
        let mut kind_label = text(28, 88, 208, 18, "Jenis laporan", 12, false);
        for k in &kinds {
            kind.add_choice(k.title());
        }
        kind.set_value(0);
        if single {
            kind.hide();
            kind_label.hide();
        }
        let offset = if single { 0 } else { 224 };
        let from = input(
            28 + offset,
            88,
            144,
            "Dari tanggal",
            &chrono::Local::now().format("%Y-%m-01").to_string(),
        );
        let to = input(
            188 + offset,
            88,
            144,
            "Sampai tanggal",
            &chrono::Local::now().date_naive().to_string(),
        );
        let mut search = input(
            348 + offset,
            88,
            if single { 480 } else { 240 },
            "Cari faktur atau nama",
            "",
        );
        search.set_trigger(CallbackTrigger::EnterKey);
        let mut refresh = button(1020, 112, 152, "Tampilkan", false);
        let mut filter_button = button(
            if single { 844 } else { 828 },
            112,
            if single { 160 } else { 176 },
            "Filter tambahan",
            false,
        );
        let mut all_dates = CheckButton::new(844, 112, 160, 34, "Semua tanggal");
        all_dates.set_label_size(13);
        all_dates.set_value(matches!(
            kinds[0],
            ReportKind::Receivables | ReportKind::Debts | ReportKind::Returns
        ));
        all_dates.set_tooltip(
            "Tampilkan seluruh tagihan belum lunas. Matikan untuk membatasi tanggal faktur.",
        );
        let filters_open = std::rc::Rc::new(std::cell::Cell::new(false));
        let mut export = button(984, 112, 188, "Ekspor Excel", false);
        let mut grid = Grid::new(28, 166, 1144, 148, &kinds[0].headers());
        let detail_title = text(28, 326, 1144, 26, "Rincian obat", 15, true);
        let mut detail_caption = text(28, 358, 1144, 22, "", 12, false);
        detail_caption.set_label_color(T::TEXT_MUTED);
        let mut items = Grid::new(
            28,
            386,
            1144,
            138,
            &[
                "Kode",
                "Obat",
                "Qty",
                "Satuan",
                "Harga (Rp)",
                "Diskon (Rp)",
                "Subtotal (Rp)",
                "Qty dasar",
                "Batch",
            ],
        );
        for (i, w) in [96, 228, 44, 76, 108, 100, 112, 122, 142]
            .iter()
            .enumerate()
        {
            items.table.set_col_width(i as i32, *w);
        }
        let mut pay = button(984, 552, 188, "Bayar", true);
        let mut returns = button(28, 552, 184, "Retur faktur", false);
        returns.set_label_color(T::DANGER_TEXT);
        let mut refund = button(228, 552, 172, "Selesaikan refund", false);
        let mut previous = button(420, 552, 108, "Sebelumnya", false);
        let page_label = text(536, 552, 164, 34, "Halaman 1 / 1", 12, false);
        let mut next = button(708, 552, 100, "Berikutnya", false);
        let mut view_invoice = button(824, 552, 144, "Lihat faktur", false);
        let current_page = Rc::new(Cell::new(0usize));
        let matched_count = Rc::new(Cell::new(0usize));
        let request = Rc::new(RefCell::new(None::<ReportRequest>));
        let status = text(28, 592, 1144, 18, "", 12, false);
        if pool.is_none() {
            disable(&mut pay);
            disable(&mut returns);
            disable(&mut refund);
            disable(&mut export);
        }
        fn filter_choice(
            x: i32,
            w: i32,
            label: &str,
            options: &[(i32, String)],
        ) -> (Frame, Choice) {
            let label = text(x, 154, w, 18, label, 12, false);
            let mut choice = Choice::new(x, 178, w, 34, None);
            style_choice(&mut choice);
            choice.add_choice("Semua");
            for (_, name) in options {
                choice.add_choice(&name.replace('|', " ").replace('/', " "));
            }
            choice.set_value(0);
            (label, choice)
        }
        let users = crate::db::named_people(pool.as_ref(), "users").unwrap_or_default();
        let customers = if let Some(pool) = &pool {
            crate::db::get_customers(pool)
                .unwrap_or_default()
                .into_iter()
                .map(|r| (r.0, r.1))
                .collect::<Vec<_>>()
        } else {
            crate::db::demo::master_rows("customers")
                .into_iter()
                .map(|r| (r[0].parse().unwrap_or(0), r[1].clone()))
                .collect()
        };
        let (operator_label, operator) = filter_choice(28, 260, "Operator", &users);
        let (customer_label, customer) = filter_choice(304, 432, "Pelanggan", &customers);
        let (payment_label, payment) = filter_choice(
            752,
            420,
            "Pembayaran",
            &[(1, "Tunai".into()), (2, "Kredit".into())],
        );
        let is_admin = user.is_admin();
        let sales_only = !user.can_access_reports();
        let detail = {
            let pool = pool.clone();
            let ks = kinds.clone();
            let k = kind.clone();
            let g = grid.clone();
            let mut i = items.clone();
            let mut t = detail_title.clone();
            let mut c = detail_caption.clone();
            move || {
                details(
                    &pool,
                    ks[k.value().max(0) as usize],
                    &g,
                    &mut i,
                    &mut t,
                    &mut c,
                );
            }
        };
        let update = {
            let page = win.clone();
            let open = filters_open.clone();
            let mut filter_button = filter_button.clone();
            let pool = pool.clone();
            let ks = kinds.clone();
            let k = kind.clone();
            let mut f = from.clone();
            let mut t = to.clone();
            let s = search.clone();
            let mut g = grid.clone();
            let mut st = status.clone();
            let mut p = pay.clone();
            let mut r = returns.clone();
            let mut refund = refund.clone();
            let mut view_invoice = view_invoice.clone();
            let mut all_dates = all_dates.clone();
            let page_number = current_page.clone();
            let matched_count = matched_count.clone();
            let request = request.clone();
            let mut previous = previous.clone();
            let mut next = next.clone();
            let mut page_label = page_label.clone();
            let mut dt = detail_title.clone();
            let mut dc = detail_caption.clone();
            let mut i = items.clone();
            let mut detail = detail.clone();
            let mut operator = operator.clone();
            let mut customer = customer.clone();
            let mut payment = payment.clone();
            let mut labels = [
                operator_label.clone(),
                customer_label.clone(),
                payment_label.clone(),
            ];
            let users = users.clone();
            let customers = customers.clone();
            move || {
                let kind = ks[k.value().max(0) as usize];
                let outstanding = matches!(kind, ReportKind::Receivables | ReportKind::Debts);
                let dates_optional = outstanding || kind == ReportKind::Returns;
                if dates_optional {
                    all_dates.show();
                    all_dates.set_tooltip(if kind == ReportKind::Returns { "Tampilkan seluruh riwayat retur, termasuk refund lama yang belum selesai." } else { "Tampilkan seluruh tagihan belum lunas. Matikan untuk membatasi tanggal faktur." });
                } else {
                    all_dates.hide();
                }
                let include_all_dates = dates_optional && all_dates.value();
                for field in [&mut f, &mut t] {
                    if include_all_dates {
                        field.deactivate();
                    } else {
                        field.activate();
                    }
                }
                let mut filter = operations::ReportFilter {
                    operator: users
                        .get((operator.value() - 1) as usize)
                        .map(|r| r.0)
                        .unwrap_or(0),
                    customer: customers
                        .get((customer.value() - 1) as usize)
                        .map(|r| r.0)
                        .unwrap_or(0),
                    doctor: 0,
                    payment: match payment.value() {
                        1 => "TUNAI".into(),
                        2 => "KREDIT".into(),
                        _ => String::new(),
                    },
                    search: s.value(),
                    page: page_number.get(),
                    all_dates: include_all_dates,
                    sales_only,
                };
                let mut result = load(
                    &pool,
                    kind,
                    &f.value(),
                    &t.value(),
                    &filter,
                    &mut g,
                    &mut st,
                );
                if let Ok(count) = result {
                    let last_page = count.saturating_sub(1) / PAGE_SIZE;
                    if page_number.get() > last_page {
                        page_number.set(last_page);
                        filter.page = last_page;
                        result = load(
                            &pool,
                            kind,
                            &f.value(),
                            &t.value(),
                            &filter,
                            &mut g,
                            &mut st,
                        );
                    }
                }
                match result {
                    Ok(count) => {
                        matched_count.set(count);
                        *request.borrow_mut() = Some(ReportRequest {
                            kind,
                            from: f.value(),
                            to: t.value(),
                            filter,
                            count,
                        });
                        page_label.set_label(&format!(
                            "Halaman {} / {}",
                            page_number.get() + 1,
                            count.div_ceil(PAGE_SIZE).max(1)
                        ));
                    }
                    Err(_) => {
                        matched_count.set(0);
                        *request.borrow_mut() = None;
                        page_label.set_label("—");
                    }
                }
                if page_number.get() > 0 {
                    previous.activate();
                } else {
                    previous.deactivate();
                }
                if (page_number.get() + 1) * PAGE_SIZE < matched_count.get() {
                    next.activate();
                } else {
                    next.deactivate();
                }
                let sale_filters = kind == ReportKind::Sales && open.get();
                if kind == ReportKind::Sales {
                    filter_button.show();
                    filter_button.set_label(if open.get() {
                        "Tutup filter"
                    } else if operator.value() > 0 || customer.value() > 0 || payment.value() > 0 {
                        "Filter aktif"
                    } else {
                        "Filter tambahan"
                    });
                } else {
                    filter_button.hide();
                }
                for c in [&mut operator, &mut customer, &mut payment] {
                    if sale_filters {
                        c.show();
                    } else {
                        c.hide();
                    }
                }
                for label in &mut labels {
                    if sale_filters {
                        label.show();
                    } else {
                        label.hide();
                    }
                }
                if financial(kind) {
                    resize_in_page(
                        &mut g.table,
                        &page,
                        28,
                        if sale_filters { 234 } else { 166 },
                        1144,
                        if sale_filters { 126 } else { 194 },
                    );
                    resize_in_page(&mut dt, &page, 28, 374, 1144, 26);
                    resize_in_page(&mut dc, &page, 28, 402, 1144, 22);
                    resize_in_page(&mut i.table, &page, 28, 430, 1144, 112);
                    dt.show();
                    dc.show();
                    i.table.show();
                    detail();
                } else {
                    resize_in_page(&mut g.table, &page, 28, 166, 1144, 358);
                    dt.hide();
                    dc.hide();
                    i.table.hide();
                }
                if pool.is_some() && matches!(kind, ReportKind::Receivables | ReportKind::Debts) {
                    p.show();
                } else {
                    p.hide();
                }
                if pool.is_some()
                    && is_admin
                    && matches!(kind, ReportKind::Sales | ReportKind::Purchases)
                {
                    r.show();
                } else {
                    r.hide();
                }
                if financial(kind) {
                    view_invoice.show();
                } else {
                    view_invoice.hide();
                }
                if pool.is_some() && is_admin && kind == ReportKind::Returns {
                    refund.show();
                } else {
                    refund.hide();
                }
            }
        };
        let open = filters_open.clone();
        let mut u = update.clone();
        filter_button.set_callback(move |_| {
            open.set(!open.get());
            u();
        });
        for mut choice in [operator, customer, payment] {
            let mut u = update.clone();
            let page = current_page.clone();
            choice.set_callback(move |_| {
                page.set(0);
                u();
            });
        }
        let mut u = update.clone();
        let page = current_page.clone();
        refresh.set_callback(move |_| {
            page.set(0);
            u();
        });
        let mut u = update.clone();
        let page = current_page.clone();
        kind.set_callback(move |_| {
            page.set(0);
            u();
        });
        let mut u = update.clone();
        let page = current_page.clone();
        search.set_callback(move |_| {
            page.set(0);
            u();
        });
        let mut u = update.clone();
        let page = current_page.clone();
        all_dates.set_callback(move |_| {
            page.set(0);
            u();
        });
        let mut u = update.clone();
        let page = current_page.clone();
        previous.set_callback(move |_| {
            page.set(page.get().saturating_sub(1));
            u();
        });
        let mut u = update.clone();
        let page = current_page.clone();
        let count = matched_count.clone();
        next.set_callback(move |_| {
            if (page.get() + 1) * PAGE_SIZE < count.get() {
                page.set(page.get() + 1);
                u();
            }
        });
        let mut d = detail;
        grid.table.set_trigger(CallbackTrigger::Release);
        grid.table.set_callback(move |_| d());
        let mut u = update.clone();
        let invoice_list = single && matches!(kinds[0], ReportKind::Sales | ReportKind::Purchases);
        let mut add_sale = add.clone();
        let list_focus = grid.table.clone();
        let mut refresh_key = refresh.clone();
        let mut keyboard_buttons = [
            previous.clone(),
            next.clone(),
            view_invoice.clone(),
            pay.clone(),
            returns.clone(),
            refund.clone(),
            refresh.clone(),
        ];
        win.handle(move |window, event| {
            if event == Event::Show {
                u();
                if invoice_list {
                    let mut table = list_focus.clone();
                    fltk::app::add_timeout3(0.0, move |_| {
                        if table.visible_r() && fltk::app::modal().is_none() {
                            let _ = table.take_focus();
                        }
                    });
                }
            }
            if invoice_list
                && window.visible_r()
                && fltk::app::modal().is_none()
                && add_sale.visible_r()
                && add_sale.active_r()
                && matches!(event, Event::KeyDown | Event::Shortcut)
                && fltk::app::event_key() == Key::F1
            {
                add_sale.do_callback();
                return true;
            }
            if window.visible_r()
                && fltk::app::modal().is_none()
                && matches!(event, Event::KeyDown | Event::Shortcut)
            {
                let key = fltk::app::event_key();
                if key == Key::F5 {
                    refresh_key.do_callback();
                    return true;
                }
                if event == Event::KeyDown && matches!(key, Key::Enter | Key::KPEnter) {
                    for button in &mut keyboard_buttons {
                        if button.has_focus() && button.active_r() && button.visible_r() {
                            button.do_callback();
                            return true;
                        }
                    }
                }
            }
            false
        });
        let mut print = button(812, 24, 156, "Cetak laporan", false);
        let mut receipt = button(
            624,
            24,
            172,
            if single {
                "Pratinjau struk"
            } else {
                "Grafik bulanan"
            },
            false,
        );
        if single && kinds[0] != ReportKind::Sales {
            receipt.hide();
        }
        let mut tools = MenuButton::new(788, 24, 180, 34, "Cetak dan ekspor");
        tools.set_frame(FrameType::RFlatBox);
        tools.set_color(T::TABLE_HEADER);
        tools.set_label_color(T::TEXT_BODY);
        tools.set_label_size(13);
        if !single || kinds[0] == ReportKind::Sales {
            let mut action = receipt.clone();
            tools.add(
                if single {
                    "Lihat struk"
                } else {
                    "Grafik bulanan"
                },
                Shortcut::None,
                MenuFlag::Normal,
                move |_| action.do_callback(),
            );
        }
        let mut action = print.clone();
        tools.add(
            "Cetak daftar",
            Shortcut::None,
            MenuFlag::Normal,
            move |_| action.do_callback(),
        );
        let mut action = export.clone();
        tools.add(
            "Ekspor Excel",
            Shortcut::None,
            if pool.is_some() {
                MenuFlag::Normal
            } else {
                MenuFlag::Inactive
            },
            move |_| action.do_callback(),
        );
        receipt.hide();
        print.hide();
        export.hide();
        let g = grid.clone();
        let p = pool.clone();
        let ks = kinds.clone();
        let k = kind.clone();
        let print_request = request.clone();
        let mut st = status.clone();
        print.set_callback(move |_| {
            let current = ks[k.value().max(0) as usize];
            let Some(request) = print_request.borrow().clone() else { st.set_label("Tampilkan laporan yang valid sebelum mencetak."); return; };
            let (data, capped) = match complete_report(p.as_ref(), &request) { Ok(data) => data, Err(e) => { st.set_label(&e); return; } };
            let values = p
                .as_ref()
                .map(operations::settings)
                .transpose()
                .ok()
                .flatten()
                .unwrap_or_else(crate::db::demo::settings);
            let title = format!(
                "{} · {}",
                operations::pharmacy_name_from_values(&values),
                current.title()
            );
            let period = report_description(&request, capped, data.len());
            let html = if current == ReportKind::ProductSales {
                crate::services::documents::grouped_sales_html(&title, &period, &data)
            } else {
                let headers = g.headers.borrow();
                let skip = usize::from(headers.first().map(String::as_str) == Some("ID"));
                let headers = headers
                    .iter()
                    .skip(skip)
                    .map(String::as_str)
                    .collect::<Vec<_>>();
                let rows = data.iter().map(|r| r[skip..].to_vec()).collect::<Vec<_>>();
                crate::services::documents::report_html(&title, &period, &headers, &rows)
            };
            if let Err(e) = crate::services::documents::open_html(&html) {
                st.set_label(&e);
            } else if capped {
                st.set_label("Laporan cetak terpotong pada 100.000 baris; persempit filter untuk hasil lengkap.");
            }
        });
        let p = pool.clone();
        let g = grid.clone();
        let mut st = status.clone();
        receipt.set_callback(move |_| {
            if !single {
                if let Err(e) = monthly_chart(p.as_ref()) {
                    st.set_label(&e);
                }
                return;
            }
            let Some(row) = g.focused() else {
                st.set_label("Pilih faktur");
                return;
            };
            let id = row[0].parse::<i32>().unwrap_or(0);
            let result = (|| -> Result<(), String> {
                let sale = if let Some(pool) = &p {
                    crate::db::get_sale(pool, id).map_err(|e| e.to_string())?
                } else {
                    crate::db::demo::sales()
                        .into_iter()
                        .find(|s| s.id == id)
                        .ok_or("Faktur tidak ditemukan")?
                };
                let settings =
                    crate::services::documents::receipt_settings(p.as_ref(), &sale, None)?;
                super::print_preview::show_receipt(sale, settings, false);
                Ok(())
            })();
            if let Err(e) = result {
                st.set_label(&e);
            }
        });
        let g = grid.clone();
        let p = pool.clone();
        let export_request = request.clone();
        let mut st = status.clone();
        export.set_callback(move |_| {
            let Some(request) = export_request.borrow().clone() else { st.set_label("Tampilkan laporan yang valid sebelum mengekspor."); return; };
            let (rows, capped) = match complete_report(p.as_ref(), &request) { Ok(data) => data, Err(e) => { st.set_label(&e); return; } };
            let Some(path) = save_path("Ekspor laporan", "Excel\t*.xlsx") else {
                return;
            };
            let result = (|| -> Result<(), String> {
                let mut workbook = rust_xlsxwriter::Workbook::new();
                let sheet = workbook.add_worksheet();
                sheet.write_string(0, 0, request.kind.title()).map_err(|e| e.to_string())?;
                sheet.write_string(1, 0, report_description(&request, capped, rows.len())).map_err(|e| e.to_string())?;
                let headers = g.headers.borrow();
                let skip = usize::from(headers.first().map(String::as_str) == Some("ID"));
                for (c, h) in headers.iter().skip(skip).enumerate() {
                    sheet
                        .write_string(3, c as u16, h)
                        .map_err(|e| e.to_string())?;
                }
                for (r, row) in rows.iter().enumerate() {
                    for (c, value) in row.iter().skip(skip).enumerate() {
                        if headers[c + skip].contains("(Rp)") || headers[c + skip] == "Qty dasar" {
                            if let Ok(n) = value.parse::<f64>() {
                                sheet
                                    .write_number(r as u32 + 4, c as u16, n)
                                    .map_err(|e| e.to_string())?;
                                continue;
                            }
                        }
                        sheet
                            .write_string(r as u32 + 4, c as u16, value)
                            .map_err(|e| e.to_string())?;
                    }
                }
                workbook.save(path).map_err(|e| e.to_string())
            })();
            st.set_label(&match result {
                Ok(()) => if capped { "Laporan diekspor dengan batas 100.000 baris; persempit filter untuk hasil lengkap.".into() } else { format!("Seluruh {} hasil yang cocok diekspor.", rows.len()) },
                Err(e) => format!("Ekspor gagal: {e}"),
            });
        });
        let g = grid.clone();
        let p = pool.clone();
        let k = kind.clone();
        let ks = kinds.clone();
        let mut st = status.clone();
        let mut u = update.clone();
        let operator = user.id;
        pay.set_callback(move |_| {
            let current = ks[k.value().max(0) as usize];
            if !matches!(current, ReportKind::Receivables | ReportKind::Debts) {
                return;
            }
            let Some(row) = g.focused() else {
                st.set_label("Pilih faktur pada tabel");
                return;
            };
            let Some(p) = &p else {
                return;
            };
            let Some(value) = fltk::dialog::input_default(
                &format!(
                    "Pembayaran {}. Sisa {}",
                    row[1],
                    rupiah(row[6].parse().unwrap_or(0.0))
                ),
                &number(row[6].parse().unwrap_or(0.0)),
            ) else {
                return;
            };
            match money_value(&value).and_then(|amount| {
                operations::pay(
                    p,
                    current == ReportKind::Receivables,
                    row[0].parse().unwrap_or(0),
                    amount,
                    operator,
                )
            }) {
                Ok(()) => u(),
                Err(e) => st.set_label(&format!("Pembayaran gagal: {e}")),
            }
        });
        let g = grid.clone();
        let p = pool.clone();
        let k = kind.clone();
        let ks = kinds.clone();
        let mut st = status.clone();
        let mut u = update.clone();
        returns.set_callback(move |_| {
            let current = ks[k.value().max(0) as usize];
            if !is_admin || !matches!(current, ReportKind::Sales | ReportKind::Purchases) {
                return;
            }
            let Some(row) = g.focused() else {
                st.set_label("Pilih faktur pada tabel");
                return;
            };
            let Some(p) = &p else {
                return;
            };
            match return_dialog(
                p,
                current == ReportKind::Sales,
                row[0].parse().unwrap_or(0),
                operator,
            ) {
                Ok(true) => u(),
                Ok(false) => {}
                Err(e) => st.set_label(&format!("Retur gagal: {e}")),
            }
        });
        let g = grid.clone();
        let p = pool.clone();
        let k = kind.clone();
        let ks = kinds.clone();
        let mut st = status.clone();
        let mut u = update.clone();
        refund.set_callback(move |_| {
            if !is_admin || ks[k.value().max(0) as usize] != ReportKind::Returns {
                return;
            }
            let Some(row) = g.focused() else {
                st.set_label("Pilih retur yang akan diselesaikan refund-nya.");
                return;
            };
            let Some(p) = &p else {
                return;
            };
            match refund_dialog(p, &row, operator) {
                Ok(true) => u(),
                Ok(false) => {}
                Err(e) => st.set_label(&format!("Refund gagal: {e}")),
            }
        });
        let g = grid.clone();
        let p = pool.clone();
        let k = kind.clone();
        let ks = kinds.clone();
        let mut st = status.clone();
        view_invoice.set_callback(move |_| {
            let current = ks[k.value().max(0) as usize];
            let Some(row) = g.focused() else {
                st.set_label("Pilih faktur pada tabel.");
                return;
            };
            if sales_only
                && matches!(current, ReportKind::Payments | ReportKind::Returns)
                && row.get(1).map(String::as_str) != Some("PENJUALAN")
            {
                st.set_label("Faktur pembelian tidak tersedia untuk Kasir.");
                return;
            }
            if let Err(e) = invoice_dialog(p.as_ref(), current, row[0].parse().unwrap_or(0)) {
                st.set_label(&e);
            }
        });
        let mut u = update;
        u();
        win.end();
        Self { win, add }
    }
}

fn monthly_chart(pool: Option<&Pool>) -> Result<(), String> {
    let Some(month) = fltk::dialog::input_default(
        "Bulan grafik (YYYY-MM):",
        &chrono::Local::now().format("%Y-%m").to_string(),
    ) else {
        return Ok(());
    };
    let from = chrono::NaiveDate::parse_from_str(&format!("{}-01", month.trim()), "%Y-%m-%d")
        .map_err(|_| "Bulan harus YYYY-MM")?;
    let to = from
        .checked_add_months(chrono::Months::new(1))
        .ok_or("Bulan di luar batas")?
        - chrono::Duration::days(1);
    let rows =
        operations::view_report(pool, ReportKind::Daily, &from.to_string(), &to.to_string())?;
    let values = pool
        .map(operations::settings)
        .transpose()?
        .unwrap_or_else(crate::db::demo::settings);
    let title = format!(
        "{} · Omzet dan laba harian",
        operations::pharmacy_name_from_values(&values)
    );
    let html = crate::services::documents::monthly_chart_html(&title, month.trim(), &rows)?;
    crate::services::documents::open_html(&html)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn financial_export_keeps_refund_due_and_marks_incomplete_results() {
        let row = (0..8).map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(
            visible_rows(ReportKind::Returns, vec![row.clone()]),
            vec![row]
        );
        let request = ReportRequest {
            kind: ReportKind::Receivables,
            from: "2026-12-01".into(),
            to: "2026-12-18".into(),
            filter: operations::ReportFilter {
                search: "Pelanggan A".into(),
                all_dates: true,
                ..Default::default()
            },
            count: EXPORT_LIMIT + 1,
        };
        let description = report_description(&request, true, EXPORT_LIMIT);
        assert!(description.contains("Seluruh tagihan belum lunas"));
        assert!(description.contains("Pelanggan A"));
        assert!(description.contains("TERPOTONG"));
        assert!(!report_description(&request, false, 12).contains("TERPOTONG"));
    }

    #[test]
    fn sales_export_hides_doctor_without_shifting_other_data() {
        let row = (0..ReportKind::Sales.headers().len())
            .map(|i| i.to_string())
            .collect::<Vec<_>>();
        let doctor = ReportKind::Sales
            .headers()
            .iter()
            .position(|h| *h == "Dokter")
            .unwrap();
        let visible = visible_rows(ReportKind::Sales, vec![row.clone()]);
        assert_eq!(visible[0].len(), row.len() - 1);
        assert_eq!(visible[0][doctor], row[doctor + 1]);
        assert_eq!(visible[0][0], row[0]);
    }
}
