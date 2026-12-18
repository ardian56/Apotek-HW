use super::components::*;
use crate::{
    db::{
        self,
        stock::{self, StockLayer, StockLot},
    },
    gui::theme::AppTheme as T,
    models::User,
};
use fltk::{
    enums::{CallbackTrigger, Event, Key},
    menu::Choice,
    prelude::*,
    window::Window,
};
use mysql::Pool;
use std::{cell::Cell, collections::BTreeMap, rc::Rc};

pub fn adjust_stock(
    pool: &Pool,
    id: i32,
    name: &str,
    unit: &str,
    batch_id: Option<i32>,
    user: &User,
) -> Result<bool, String> {
    if !user.can_adjust_stock() {
        return Err("Stok opname hanya untuk Admin atau Gudang".into());
    }
    let lots = stock::lots(pool, Some(id)).map_err(|e| e.to_string())?;
    if lots.is_empty() {
        return Err("Belum ada batch. Catat stok masuk melalui pembelian terlebih dahulu.".into());
    }
    let mut win = Window::default()
        .with_size(640, 440)
        .with_label("Hitung stok batch");
    win.set_color(T::BG_APP);
    text(24, 20, 592, 30, name, 20, true);
    text(
        24,
        62,
        592,
        32,
        "Hitung satu batch fisik dan ED. Stok normal dan rusak dicatat terpisah.",
        12,
        false,
    );
    text(
        24,
        106,
        592,
        18,
        "Batch · ED · stok normal · rusak/karantina",
        12,
        false,
    );
    let mut batch = Choice::new(24, 130, 592, 34, None);
    style_choice(&mut batch);
    for lot in &lots {
        batch.add_choice(
            &format!(
                "{} · {} · {} normal / {} rusak {}",
                if lot.batch.trim().is_empty() { "Tanpa nomor batch" } else { &lot.batch },
                lot.expiry.as_deref().unwrap_or("Tanpa ED"),
                lot.stock,
                lot.quarantine,
                unit,
            )
            .replace('|', " ")
            .replace('/', " "),
        );
    }
    let index = lots
        .iter()
        .position(|lot| Some(lot.id) == batch_id)
        .unwrap_or(0);
    batch.set_value(index as i32);
    let mut quantity = input(
        24,
        184,
        180,
        &format!("Stok normal ({unit})"),
        &lots[index].stock.to_string(),
    );
    let quarantine = input(
        224,
        184,
        180,
        &format!("Rusak / karantina ({unit})"),
        &lots[index].quarantine.to_string(),
    );
    let reason = input(24, 258, 592, "Alasan (maks. 50 karakter)", "");
    let mut status = text(24, 328, 592, 28, "", 12, false);
    let mut cancel = button(24, 382, 112, "Batal [Esc]", false);
    let mut save = button(432, 382, 184, "Simpan [F3]", true);
    let data = Rc::new(lots);
    let lots = data.clone();
    let mut normal_input = quantity.clone();
    let mut damaged_input = quarantine.clone();
    batch.set_callback(move |choice| {
        if let Some(lot) = lots.get(choice.value() as usize) {
            normal_input.set_value(&lot.stock.to_string());
            damaged_input.set_value(&lot.quarantine.to_string());
        }
    });
    let saved = Rc::new(Cell::new(false));
    let done = saved.clone();
    let selected = batch.clone();
    let normal = quantity.clone();
    let damaged = quarantine.clone();
    let why = reason.clone();
    let pool = pool.clone();
    let operator = user.id;
    let mut window = win.clone();
    save.set_callback(move |_| {
        if done.get() {
            return;
        }
        let result = (|| -> Result<(), String> {
            let lot = data.get(selected.value() as usize).ok_or("Pilih batch")?;
            let parse = |value: &str| {
                value
                    .trim()
                    .parse::<i32>()
                    .map_err(|_| "Stok fisik harus bilangan bulat".to_string())
            };
            stock::save_opname(
                &pool,
                lot,
                parse(&normal.value())?,
                parse(&damaged.value())?,
                &why.value(),
                operator,
            )
            .map_err(|e| e.to_string())
        })();
        match result {
            Ok(()) => {
                done.set(true);
                window.hide();
            }
            Err(error) => status.set_label(&error),
        }
    });
    let mut window = win.clone();
    cancel.set_callback(move |_| window.hide());
    let mut save_key = save.clone();
    let mut damaged_next = quarantine.clone();
    let mut reason_next = reason.clone();
    let normal = quantity.clone();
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
                save_key.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if normal.has_focus() => {
                focus_input(&mut damaged_next);
                true
            }
            Key::Enter | Key::KPEnter if damaged_next.has_focus() => {
                focus_input(&mut reason_next);
                true
            }
            Key::Enter | Key::KPEnter if reason_next.has_focus() || save_key.has_focus() => {
                save_key.do_callback();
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
    win.set_callback(|window| window.hide());
    win.show();
    focus_input(&mut quantity);
    while win.shown() {
        fltk::app::wait();
    }
    fltk::app::delete_widget(win);
    Ok(saved.get())
}

fn demo_lots() -> Vec<StockLot> {
    let mut result = BTreeMap::<(i32, String, Option<String>), StockLot>::new();
    for product in db::demo::products() {
        for batch in product.batches {
            let key = (
                product.id,
                batch.batch_no.to_lowercase(),
                batch.expired_date.clone(),
            );
            let lot = result.entry(key).or_insert_with(|| StockLot {
                id: batch.id,
                product_id: product.id,
                code: product.code.clone(),
                name: product.name.clone(),
                unit: product.base_unit.clone(),
                batch: batch.batch_no.clone(),
                expiry: batch.expired_date.clone(),
                stock: 0,
                quarantine: 0,
                layers: vec![],
            });
            lot.id = lot.id.min(batch.id);
            lot.stock += i64::from(batch.stock);
            lot.layers.push(StockLayer {
                id: batch.id,
                stock: batch.stock,
                quarantine: 0,
            });
        }
    }
    result.into_values().collect()
}

pub struct StokOpnameView {
    pub win: Window,
}

impl StokOpnameView {
    pub fn new(pool: Option<Pool>, user: User) -> Self {
        let mut win = Window::new(0, 108, 1200, 612, None);
        win.set_color(T::BG_APP);
        page_header("Stok opname", "Hitung per batch fisik dan ED · Normal dan karantina terpisah · Enter hitung · F5 muat ulang.");
        let mut search = input(28, 92, 620, "Cari kode, obat, atau batch", "");
        search.set_trigger(CallbackTrigger::EnterKeyAlways);
        let mut refresh = button(668, 116, 180, "Muat ulang [F5]", false);
        let status = text(28, 592, 1144, 18, "", 12, false);
        let mut grid = Grid::new(
            28,
            174,
            1144,
            350,
            &[
                "ID",
                "ID obat",
                "Kode",
                "Obat",
                "Satuan",
                "Batch",
                "ED",
                "Stok",
                "Rusak / karantina",
            ],
        );
        for (column, width) in [0, 0, 140, 280, 100, 180, 170, 104, 152].iter().enumerate() {
            grid.table.set_col_width(column as i32, *width);
        }
        let mut save = button(28, 552, 240, "Catat stok fisik [Enter]", true);
        if pool.is_none() || !user.can_adjust_stock() {
            disable(&mut save);
        }
        let update = {
            let pool = pool.clone();
            let mut grid = grid.clone();
            let mut status = status.clone();
            let query = search.clone();
            move || {
                let result = if let Some(pool) = &pool {
                    stock::lots(pool, None).map_err(|e| e.to_string())
                } else {
                    Ok(demo_lots())
                };
                match result {
                    Ok(lots) => {
                        let query = query.value().trim().to_lowercase();
                        let rows = lots
                            .into_iter()
                            .filter(|lot| {
                                query.is_empty()
                                    || [&lot.code, &lot.name, &lot.batch]
                                        .into_iter()
                                        .any(|value| value.to_lowercase().contains(&query))
                            })
                            .map(|lot| {
                                vec![
                                    lot.id.to_string(),
                                    lot.product_id.to_string(),
                                    lot.code,
                                    lot.name,
                                    lot.unit,
                                    if lot.batch.trim().is_empty() { "Tanpa nomor batch".into() } else { lot.batch },
                                    lot.expiry.unwrap_or_else(|| "Tanpa ED".into()),
                                    lot.stock.to_string(),
                                    lot.quarantine.to_string(),
                                ]
                            })
                            .collect::<Vec<_>>();
                        status.set_label(&format!("{} batch fisik. Normal dan karantina dihitung terpisah; batch nol, kedaluwarsa, dan obat nonaktif tetap tampil.", rows.len()));
                        grid.set(rows);
                        if grid.focused_row().is_none() {
                            grid.select_first();
                        }
                    }
                    Err(error) => {
                        grid.set(vec![]);
                        status.set_label(&format!("Stok gagal dimuat: {error}"));
                    }
                }
            }
        };
        let mut update_refresh = update.clone();
        refresh.set_callback(move |_| update_refresh());
        let mut update_search = update.clone();
        let mut table = grid.table.clone();
        search.set_callback(move |_| {
            update_search();
            let _ = table.take_focus();
        });
        let selected = grid.clone();
        let mut table = grid.table.clone();
        let source = pool.clone();
        let mut status = status.clone();
        let mut update_saved = update.clone();
        save.set_callback(move |_| {
            let Some(pool) = &source else { return; };
            let Some(row) = selected.focused() else { status.set_label("Pilih satu batch pada tabel"); return; };
            match adjust_stock(pool, row[1].parse().unwrap_or(0), &row[3], &row[4], row[0].parse().ok(), &user) {
                Ok(true) => { update_saved(); status.set_label("Hitungan batch selesai; perubahan normal dan karantina dicatat pada kartu stok"); }
                Ok(false) => (),
                Err(error) => status.set_label(&error),
            }
            let _ = table.take_focus();
        });
        let mut update_show = update.clone();
        let mut table = grid.table.clone();
        win.handle(move |window, event| {
            if event == Event::Show {
                update_show();
                let _ = table.take_focus();
            }
            if window.visible_r()
                && fltk::app::modal().is_none()
                && matches!(event, Event::KeyDown | Event::Shortcut)
            {
                match fltk::app::event_key() {
                    Key::F5 => {
                        refresh.do_callback();
                        return true;
                    }
                    Key::Enter | Key::KPEnter if table.has_focus() || save.has_focus() => {
                        if save.active() {
                            save.do_callback();
                        }
                        return true;
                    }
                    _ => (),
                }
            }
            false
        });
        let mut initial = update;
        initial();
        win.end();
        Self { win }
    }
}
