use super::components::*;
use crate::{
    db::{
        cash::{self, CashRecap},
        operations,
    },
    gui::theme::AppTheme as T,
    models::User,
};
use fltk::{
    enums::{CallbackTrigger, Event, Key, Shortcut},
    prelude::*,
    window::Window,
};
use mysql::Pool;
use std::{cell::RefCell, rc::Rc};

fn movement_dialog(pool: Pool, day: String, incoming: bool, operator: i32) -> bool {
    let mut win = Window::default()
        .with_size(520, 290)
        .with_label(if incoming { "Kas masuk" } else { "Kas keluar" });
    win.set_color(T::BG_APP);
    text(
        24,
        20,
        472,
        30,
        &format!(
            "{} · {day}",
            if incoming { "Kas masuk" } else { "Kas keluar" }
        ),
        20,
        true,
    );
    let mut amount = money_input(24, 70, 160, "Nominal (Rp)", "0");
    let reason = input(200, 70, 296, "Alasan", "");
    let mut status = text(24, 140, 472, 42, "", 12, false);
    let mut cancel = button(24, 212, 120, "Batal [Esc]", false);
    let mut save = button(320, 212, 176, "Simpan [F3]", true);
    let saved = Rc::new(std::cell::Cell::new(false));
    let done = saved.clone();
    let value = amount.clone();
    let why = reason.clone();
    let mut w = win.clone();
    save.set_callback(move |_| {
        if done.get() {
            return;
        }
        match money_value(&value.value())
            .and_then(|v| cash::add_movement(&pool, &day, incoming, v, &why.value(), operator))
        {
            Ok(()) => {
                done.set(true);
                w.hide();
            }
            Err(e) => status.set_label(&e),
        }
    });
    let mut w = win.clone();
    cancel.set_callback(move |_| w.hide());
    let mut next = reason.clone();
    let value = amount.clone();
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
            Key::Enter | Key::KPEnter if value.has_focus() => {
                focus_input(&mut next);
                true
            }
            Key::Enter | Key::KPEnter if next.has_focus() || save.has_focus() => {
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
    saved.get()
}

pub struct CashRecapView {
    pub win: Window,
}
impl CashRecapView {
    pub fn new(pool: Option<Pool>, user: User) -> Self {
        let mut win = Window::new(0, 108, 1200, 612, None);
        win.set_color(T::BG_APP);
        page_header("Rekap kas", "Saldo awal + penerimaan − pengeluaran. Refund dihitung setelah uang dibayar atau diterima.");
        let mut day = input(
            28,
            92,
            180,
            "Tanggal (YYYY-MM-DD)",
            &chrono::Local::now().date_naive().to_string(),
        );
        day.set_trigger(CallbackTrigger::EnterKeyAlways);
        let mut refresh = button(224, 116, 180, "Muat ulang [F5]", false);
        let mut opening = money_input(424, 92, 160, "Saldo awal (Rp)", "0");
        opening.set_tooltip(
            "Isi saldo awal untuk tanggal ini; saldo hari sebelumnya tidak dipindahkan otomatis.",
        );
        let mut save_opening = button(600, 116, 176, "Simpan saldo awal", false);
        let mut actual = money_input(792, 92, 160, "Kas fisik (Rp)", "0");
        let mut save_count = button(968, 116, 204, "Simpan hitungan [F3]", true);
        let mut totals = Grid::new(28, 174, 496, 310, &["Pergerakan kas", "Nominal (Rp)"]);
        totals.table.set_col_width(0, 320);
        totals.table.set_col_width(1, 156);
        let mut movements = Grid::new(
            548,
            174,
            624,
            310,
            &["Waktu", "Jenis", "Nominal (Rp)", "Alasan", "Operator"],
        );
        for (i, width) in [88, 72, 112, 210, 122].iter().enumerate() {
            movements.table.set_col_width(i as i32, *width);
        }
        text(28, 500, 192, 34, "Kas seharusnya", 14, true);
        let mut expected = text(224, 500, 300, 34, "Rp 0", 24, true);
        expected.set_label_color(T::PRIMARY);
        let mut incoming = button(548, 500, 184, "Kas masuk [F2]", false);
        let mut outgoing = button(748, 500, 184, "Kas keluar [F4]", false);
        incoming.set_tooltip(
            "Kas masuk di luar faktur, cicilan, dan refund yang sudah dicatat otomatis.",
        );
        outgoing.set_tooltip(
            "Kas keluar di luar faktur, cicilan, dan refund yang sudah dicatat otomatis.",
        );
        let count_status = text(28, 542, 1144, 40, "Belum ada hitungan fisik.", 12, false);
        let status = text(28, 592, 1144, 18, "", 12, false);
        if pool.is_none() || !user.can_record_cash() {
            for b in [
                &mut save_opening,
                &mut save_count,
                &mut incoming,
                &mut outgoing,
            ] {
                disable(b);
            }
            opening.set_readonly(true);
            actual.set_readonly(true);
        }
        let snapshot = Rc::new(RefCell::new(None::<CashRecap>));
        let update = {
            let pool = pool.clone();
            let day = day.clone();
            let mut opening = opening.clone();
            let mut actual = actual.clone();
            let mut total = totals.clone();
            let mut movements = movements.clone();
            let mut expected = expected.clone();
            let mut count_status = count_status.clone();
            let mut status = status.clone();
            let snapshot = snapshot.clone();
            move || {
                *snapshot.borrow_mut() = None;
                let result = if let Some(p) = &pool {
                    cash::recap(p, &day.value())
                } else {
                    operations::date(&day.value()).map(|day| CashRecap {
                        day,
                        opening: 200000.0,
                        totals: vec![
                            ("Penjualan awal".into(), 350000.0),
                            ("Kas keluar manual".into(), -25000.0),
                        ],
                        movements: vec![vec![
                            "10:00".into(),
                            "Keluar".into(),
                            "25000".into(),
                            "Contoh biaya kantong".into(),
                            "Operator contoh".into(),
                        ]],
                        ..CashRecap::default()
                    })
                };
                match result {
                    Ok(recap) => {
                        opening.set_value(&number(recap.opening));
                        actual.set_value(&number(recap.actual.unwrap_or(0.0)));
                        let mut rows = vec![vec!["Saldo awal".into(), recap.opening.to_string()]];
                        rows.extend(
                            recap
                                .totals
                                .iter()
                                .map(|(label, amount)| vec![label.clone(), amount.to_string()]),
                        );
                        total.set(rows);
                        if total.focused_row().is_none() {
                            total.select_first();
                        }
                        movements.set(recap.movements.clone());
                        expected.set_label(&rupiah(recap.expected()));
                        count_status.set_label(&if let Some(actual) = recap.actual {
                            format!("Kas fisik {} · seharusnya saat dihitung {} · selisih {} · {} oleh {}. {}", rupiah(actual), rupiah(recap.expected_at_count.unwrap_or(0.0)), rupiah(actual-recap.expected_at_count.unwrap_or(0.0)), recap.counted_at.as_deref().unwrap_or(""), recap.counted_by,
                                if recap.count_is_current() { "Hitungan sesuai data terakhir." } else { "Kas berubah; hitung ulang." })
                        } else { "Belum ada hitungan fisik.".into() });
                        status.set_label(if pool.is_none() { "Contoh rekap kas; pencatatan dinonaktifkan." } else { "Rekap seluruh apotek per hari. Semua pembayaran dicatat sebagai kas; saldo awal diisi per tanggal." });
                        *snapshot.borrow_mut() = Some(recap);
                    }
                    Err(e) => {
                        total.set(vec![]);
                        movements.set(vec![]);
                        expected.set_label("—");
                        count_status.set_label("");
                        status.set_label(&e);
                    }
                }
            }
        };
        let mut u = update.clone();
        refresh.set_callback(move |_| u());
        let mut u = update.clone();
        let mut table = totals.table.clone();
        day.set_callback(move |_| {
            u();
            let _ = table.take_focus();
        });
        let p = pool.clone();
        let data = snapshot.clone();
        let selected_day = day.clone();
        let value = opening.clone();
        let mut st = status.clone();
        let mut u = update.clone();
        let operator = user.id;
        save_opening.set_callback(move |_| {
            let result = (|| -> Result<(), String> {
                let p = p.as_ref().ok_or("Database belum terhubung")?;
                let recap = data
                    .borrow()
                    .clone()
                    .ok_or("Muat ulang rekap terlebih dahulu")?;
                if operations::date(&selected_day.value())? != recap.day {
                    return Err("Tanggal berubah. Muat ulang rekap terlebih dahulu.".into());
                }
                cash::set_opening(
                    p,
                    &recap.day,
                    money_value(&value.value())?,
                    recap.revision,
                    operator,
                )
            })();
            match result {
                Ok(()) => {
                    u();
                    st.set_label("Saldo awal tersimpan");
                }
                Err(e) => st.set_label(&e),
            }
        });
        let p = pool.clone();
        let data = snapshot.clone();
        let selected_day = day.clone();
        let value = actual.clone();
        let mut st = status.clone();
        let mut u = update.clone();
        save_count.set_callback(move |_| {
            let result = (|| -> Result<(), String> {
                let p = p.as_ref().ok_or("Database belum terhubung")?;
                let recap = data
                    .borrow()
                    .clone()
                    .ok_or("Muat ulang rekap terlebih dahulu")?;
                if operations::date(&selected_day.value())? != recap.day {
                    return Err("Tanggal berubah. Muat ulang rekap terlebih dahulu.".into());
                }
                cash::save_count(p, &recap, money_value(&value.value())?, operator)
            })();
            match result {
                Ok(()) => {
                    u();
                    st.set_label("Hitungan kas fisik tersimpan");
                }
                Err(e) => st.set_label(&e),
            }
        });
        for (mut button, incoming) in [(incoming.clone(), true), (outgoing.clone(), false)] {
            let p = pool.clone();
            let data = snapshot.clone();
            let selected_day = day.clone();
            let mut u = update.clone();
            let mut st = status.clone();
            button.set_callback(move |_| {
                let Some(p) = &p else {
                    return;
                };
                let Some(recap) = data.borrow().clone() else {
                    st.set_label("Muat ulang rekap terlebih dahulu");
                    return;
                };
                if selected_day.value().trim() != recap.day {
                    st.set_label("Tanggal berubah. Muat ulang rekap terlebih dahulu.");
                    return;
                }
                if movement_dialog(p.clone(), recap.day, incoming, operator) {
                    u();
                    st.set_label("Pergerakan kas tersimpan");
                }
            });
        }
        let mut u = update.clone();
        let mut table = totals.table.clone();
        win.handle(move |window, event| {
            if event == Event::Show {
                u();
                let _ = table.take_focus();
            }
            if !window.visible_r()
                || fltk::app::modal().is_some()
                || !matches!(event, Event::KeyDown | Event::Shortcut)
                || fltk::app::event_state().contains(Shortcut::Alt)
            {
                return false;
            }
            let key = fltk::app::event_key();
            let action = match key {
                Key::F2 => Some(&mut incoming),
                Key::F4 => Some(&mut outgoing),
                Key::F3 => Some(&mut save_count),
                Key::F5 => Some(&mut refresh),
                Key::Enter | Key::KPEnter if opening.has_focus() => Some(&mut save_opening),
                Key::Enter | Key::KPEnter if actual.has_focus() => Some(&mut save_count),
                _ => None,
            };
            if let Some(button) = action {
                if button.active() {
                    button.do_callback();
                }
                return true;
            }
            for button in [
                &mut incoming,
                &mut outgoing,
                &mut save_count,
                &mut save_opening,
                &mut refresh,
            ] {
                if event == Event::KeyDown
                    && matches!(key, Key::Enter | Key::KPEnter)
                    && button.has_focus()
                {
                    if button.active() {
                        button.do_callback();
                    }
                    return true;
                }
            }
            false
        });
        let mut u = update;
        u();
        win.end();
        Self { win }
    }
}
