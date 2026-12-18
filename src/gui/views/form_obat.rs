use super::components::*;
use crate::{gui::theme::AppTheme as T, models::Product};
use fltk::{
    button::Button, enums::CallbackTrigger, input::Input, menu::Choice, prelude::*, window::Window,
};
use std::{cell::RefCell, rc::Rc};

fn configured_units(base: &str, second: &str, third: &str) -> Vec<String> {
    let mut names = Vec::<String>::new();
    for name in [base, second, third] {
        let name = name.trim();
        if !name.is_empty() && !names.iter().any(|value| value.eq_ignore_ascii_case(name)) {
            names.push(name.to_string());
        }
    }
    names
}

#[derive(Clone)]
pub struct FormObatModal {
    pub win: Window,
    pub input_kode: Input,
    pub btn_barcode: Button,
    pub input_nama: Input,
    pub choice_kategori: Choice,
    pub choice_suplier: Choice,
    pub input_satuan_dasar: Input,
    pub choice_satuan_beli: Choice,
    pub purchase_units: Rc<RefCell<Vec<String>>>,
    pub input_harga_beli: Input,
    pub input_min_stok: Input,
    pub input_harga_jual_1: Input,
    pub input_nama_satuan_2: Input,
    pub input_konversi_2: Input,
    pub input_harga_jual_2: Input,
    pub input_nama_satuan_3: Input,
    pub input_konversi_3: Input,
    pub input_harga_jual_3: Input,
    pub input_no_batch: Input,
    pub input_expired: Input,
    pub input_stok_awal: Input,
    pub btn_batal: Button,
    pub btn_simpan: Button,
}
impl FormObatModal {
    pub fn new(existing: Option<&Product>) -> Self {
        let title = if existing.is_some() {
            "Edit obat"
        } else {
            "Tambah obat"
        };
        let mut win = Window::default().with_size(680, 660).with_label(title);
        win.set_color(T::BG_APP);
        text(16, 20, 648, 32, title, 22, true);
        text(
            16,
            58,
            648,
            20,
            "Scan barcode asli kemasan. Buat barcode hanya untuk obat yang belum punya.",
            12,
            false,
        );
        let mut input_kode = input(16, 88, 180, "Barcode kemasan / kode", "");
        input_kode.set_tooltip("Scan kemasan atau tempel hasil scan HP. Kode disimpan sebagai teks, termasuk nol di depan.");
        let mut btn_barcode = button(212, 112, 132, "Buat barcode", false);
        btn_barcode.set_tooltip("Gunakan hanya jika kemasan obat belum memiliki barcode.");
        let mut input_nama = input(360, 88, 304, "Nama obat dan dosis", "");
        text(16, 162, 180, 18, "Kategori", 12, false);
        let mut choice_kategori = Choice::new(16, 186, 180, 34, None);
        style_choice(&mut choice_kategori);
        choice_kategori.add_choice("Obat bebas|Obat keras|Alat kesehatan|Vitamin|Lainnya");
        choice_kategori.set_value(0);
        text(212, 162, 216, 18, "Suplier utama", 12, false);
        let mut choice_suplier = Choice::new(212, 186, 216, 34, None);
        style_choice(&mut choice_suplier);
        choice_suplier.add_choice("Tanpa suplier");
        choice_suplier.set_value(0);
        let mut input_satuan_dasar = input(444, 162, 104, "Satuan dasar", "Tablet");
        let mut input_min_stok = input(564, 162, 100, "Stok minimum", "10");
        let mut input_harga_beli = money_input(16, 236, 180, "Harga beli dasar (Rp)", "0");
        text(444, 236, 220, 18, "Satuan beli", 12, false);
        let mut choice_satuan_beli = Choice::new(444, 260, 220, 34, None);
        style_choice(&mut choice_satuan_beli);
        choice_satuan_beli.set_tooltip("Pilih dari satuan dasar, kedua, atau ketiga yang diisi pada form ini. Pembelian mengikuti pilihan master ini.");
        let mut input_harga_jual_1 = money_input(212, 236, 216, "Harga jual dasar (Rp)", "0");
        let mut input_nama_satuan_2 = input(16, 310, 200, "Satuan kedua", "");
        let mut input_konversi_2 = input(232, 310, 120, "Isi satuan dasar", "1");
        let mut input_harga_jual_2 =
            money_input(368, 310, 296, "Harga jual satuan kedua (Rp)", "0");
        let mut input_nama_satuan_3 = input(16, 384, 200, "Satuan ketiga", "");
        let mut input_konversi_3 = input(232, 384, 120, "Isi satuan dasar", "1");
        let mut input_harga_jual_3 =
            money_input(368, 384, 296, "Harga jual satuan ketiga (Rp)", "0");
        let mut input_no_batch = input(16, 458, 180, "Nomor batch awal", "");
        let mut input_expired = input(212, 458, 216, "Kedaluwarsa (YYYY-MM-DD)", "");
        let mut input_stok_awal = input(444, 458, 220, "Stok awal (satuan dasar)", "0");
        let mut btn_batal = button(400, 588, 110, "Batal [Esc]", false);
        let btn_simpan = button(526, 588, 138, "Simpan [F3]", true);
        let mut close = win.clone();
        btn_batal.set_callback(move |_| close_modal(&mut close));
        if let Some(p) = existing {
            input_kode.set_value(&p.code);
            input_nama.set_value(&p.name);
            input_satuan_dasar.set_value(&p.base_unit);
            input_min_stok.set_value(&p.min_stock.to_string());
            input_harga_beli.set_value(&number(p.buy_price));
            if let Some(u) = p
                .units
                .iter()
                .find(|u| u.unit_name.eq_ignore_ascii_case(&p.base_unit) && u.conversion_qty == 1)
            {
                input_harga_jual_1.set_value(&number(u.sell_price));
            }
            let additional_units = p
                .units
                .iter()
                .filter(|u| !u.unit_name.eq_ignore_ascii_case(&p.base_unit))
                .collect::<Vec<_>>();
            if let Some(u) = additional_units.first() {
                input_nama_satuan_2.set_value(&u.unit_name);
                input_konversi_2.set_value(&u.conversion_qty.to_string());
                input_harga_jual_2.set_value(&number(u.sell_price));
            }
            if let Some(u) = additional_units.get(1) {
                input_nama_satuan_3.set_value(&u.unit_name);
                input_konversi_3.set_value(&u.conversion_qty.to_string());
                input_harga_jual_3.set_value(&number(u.sell_price));
            }
            if let Some(b) = p.batches.first() {
                input_no_batch.set_value(&b.batch_no);
                input_expired.set_value(b.expired_date.as_deref().unwrap_or(""));
                input_stok_awal.set_value(&b.stock.to_string());
            }
        }
        let names = configured_units(
            &input_satuan_dasar.value(),
            &input_nama_satuan_2.value(),
            &input_nama_satuan_3.value(),
        );
        for name in &names {
            choice_satuan_beli.add_choice(&name.replace('|', " ").replace('/', " "));
        }
        choice_satuan_beli.set_value(
            existing
                .and_then(|product| {
                    names
                        .iter()
                        .position(|name| name.eq_ignore_ascii_case(&product.purchase_unit))
                })
                .unwrap_or(0) as i32,
        );
        let purchase_units = Rc::new(RefCell::new(names));
        let refresh_units = {
            let base = input_satuan_dasar.clone();
            let second = input_nama_satuan_2.clone();
            let third = input_nama_satuan_3.clone();
            let names = purchase_units.clone();
            let mut choice = choice_satuan_beli.clone();
            move || {
                let selected_index = choice.value().max(0) as usize;
                let selected = names.borrow().get(choice.value().max(0) as usize).cloned();
                let values = configured_units(&base.value(), &second.value(), &third.value());
                choice.clear();
                for value in &values {
                    choice.add_choice(&value.replace('|', " ").replace('/', " "));
                }
                choice.set_value(
                    selected
                        .and_then(|selected| {
                            values
                                .iter()
                                .position(|value| value.eq_ignore_ascii_case(&selected))
                        })
                        .unwrap_or_else(|| {
                            if selected_index < values.len() {
                                selected_index
                            } else {
                                0
                            }
                        }) as i32,
                );
                *names.borrow_mut() = values;
            }
        };
        for field in [
            &mut input_satuan_dasar,
            &mut input_nama_satuan_2,
            &mut input_nama_satuan_3,
        ] {
            field.set_trigger(CallbackTrigger::Changed);
            let mut refresh = refresh_units.clone();
            field.set_callback(move |_| refresh());
        }
        win.end();
        win.make_modal(true);
        win.set_callback(close_modal);
        Self {
            win,
            input_kode,
            btn_barcode,
            input_nama,
            choice_kategori,
            choice_suplier,
            input_satuan_dasar,
            choice_satuan_beli,
            purchase_units,
            input_harga_beli,
            input_min_stok,
            input_harga_jual_1,
            input_nama_satuan_2,
            input_konversi_2,
            input_harga_jual_2,
            input_nama_satuan_3,
            input_konversi_3,
            input_harga_jual_3,
            input_no_batch,
            input_expired,
            input_stok_awal,
            btn_batal,
            btn_simpan,
        }
    }
}
