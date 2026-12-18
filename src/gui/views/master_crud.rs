use super::components::*;
use crate::{db, gui::theme::AppTheme as T, models::User};
use fltk::{
    enums::{CallbackTrigger, Event, Key},
    input::InputType,
    menu::Choice,
    prelude::*,
    window::Window,
};
use mysql::{params, prelude::*, Pool, Value};
use std::{cell::Cell, rc::Rc};

pub struct MasterSimpleView {
    pub win: Window,
}

const PAGE_SIZE: usize = 100;

pub(crate) fn master_rows(
    pool: &Pool,
    table: &str,
    columns: &[&str],
    search: &str,
    active: i32,
    page: Option<usize>,
) -> Result<(Vec<Vec<String>>, usize, usize), String> {
    if !matches!(table, "suppliers" | "customers" | "salespeople" | "users")
        || columns.is_empty()
        || columns.iter().any(|column| {
            !column
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
        || !(0..=2).contains(&active)
    {
        return Err("Jenis master atau filter tidak valid".into());
    }
    let searchable = columns
        .iter()
        .filter(|column| **column != "is_active")
        .map(|column| format!("COALESCE(CAST({column} AS CHAR),'') LIKE :search"))
        .collect::<Vec<_>>()
        .join(" OR ");
    let condition = format!("(:active=2 OR is_active=:flag) AND ({searchable})");
    let pattern = search
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let params = params! {"active"=>active, "flag"=>if active == 1 { 0 } else { 1 }, "search"=>format!("%{pattern}%")};
    let mut conn = pool.get_conn().map_err(|error| error.to_string())?;
    let count: usize = conn
        .exec_first(
            format!("SELECT COUNT(*) FROM {table} WHERE {condition}"),
            params.clone(),
        )
        .map_err(|error| error.to_string())?
        .unwrap_or(0);
    let current = page.unwrap_or(0).min(count.saturating_sub(1) / PAGE_SIZE);
    let status_column = if columns.contains(&"is_active") {
        ""
    } else {
        ",is_active"
    };
    let limit = if page.is_some() {
        format!(" LIMIT {PAGE_SIZE} OFFSET {}", current * PAGE_SIZE)
    } else {
        String::new()
    };
    let sql = format!(
        "SELECT id,{}{status_column} FROM {table} WHERE {condition} ORDER BY id DESC{limit}",
        columns.join(",")
    );
    let data: Vec<mysql::Row> = conn.exec(sql, params).map_err(|error| error.to_string())?;
    let rows = data
        .into_iter()
        .map(|r| {
            r.unwrap()
                .into_iter()
                .map(|v| match v {
                    Value::NULL => String::new(),
                    Value::Bytes(b) => String::from_utf8_lossy(&b).into_owned(),
                    Value::Int(n) => n.to_string(),
                    Value::UInt(n) => n.to_string(),
                    v => v.as_sql(true),
                })
                .collect()
        })
        .collect();
    Ok((rows, count, current))
}

pub(crate) fn set_master_active(
    pool: &Pool,
    table: &str,
    id: &str,
    active: bool,
    operator: i32,
) -> mysql::Result<()> {
    if !matches!(table, "suppliers" | "customers" | "salespeople" | "users") {
        return Err(db::input_error("Jenis master tidak valid"));
    }
    let id = id
        .parse::<i32>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| db::input_error("Pilih data master yang valid"))?;
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(mysql::TxOpts::default())?;
    let role = db::operations::lock_operator(&mut tx, operator)?;
    if table == "users" && !role.eq_ignore_ascii_case("ADMIN") {
        return Err(db::input_error("Akun karyawan hanya dapat diubah Admin"));
    }
    if table == "users" && !active {
        let admins: Vec<i32> = tx.query(
            "SELECT id FROM users WHERE role='ADMIN' AND is_active=1 ORDER BY id FOR UPDATE",
        )?;
        if admins.contains(&id) && admins.len() <= 1 {
            return Err(db::input_error("Minimal satu admin harus tetap aktif"));
        }
    }
    let found: Option<i32> = tx.exec_first(
        format!("SELECT id FROM {table} WHERE id=:id FOR UPDATE"),
        params! {"id"=>id},
    )?;
    if found.is_none() {
        return Err(db::input_error("Data master tidak ditemukan"));
    }
    tx.exec_drop(
        format!("UPDATE {table} SET is_active=:active WHERE id=:id"),
        params! {"active"=>active,"id"=>id},
    )?;
    tx.commit()
}

fn editor(
    pool: Pool,
    table: &'static str,
    columns: Vec<&'static str>,
    labels: Vec<&'static str>,
    existing: Option<Vec<String>>,
    user: User,
    mut updated: impl FnMut() + 'static,
) {
    let account = table == "users";
    let height = 144 + (labels.len() as i32 + if account { 1 } else { 0 }) * 76;
    let mut win = Window::default()
        .with_size(660, height)
        .with_label(if existing.is_some() {
            if account {
                "Edit akun karyawan"
            } else {
                "Edit data"
            }
        } else {
            if account {
                "Tambah akun karyawan"
            } else {
                "Tambah data"
            }
        });
    win.set_color(T::BG_APP);
    let mut inputs = Vec::new();
    for (i, label) in labels.iter().enumerate() {
        inputs.push(input(24, 20 + i as i32 * 76, 612, label, {
            let stored = existing
                .as_ref()
                .and_then(|r| r.get(i + 1))
                .map(String::as_str)
                .unwrap_or(if columns[i] == "is_active" {
                    "1"
                } else if columns[i] == "role" {
                    "KASIR"
                } else {
                    ""
                });
            if account && columns[i] == "is_active" {
                match stored {
                    "Aktif" => "1",
                    "Nonaktif" => "0",
                    _ => stored,
                }
            } else {
                stored
            }
        }));
    }
    if let Some(index) = columns.iter().position(|column| *column == "notes") {
        inputs[index].set_type(InputType::Multiline);
        inputs[index].resize(24, 44 + index as i32 * 76, 612, 66);
    }
    let mut focus_fields = inputs
        .iter()
        .map(|field| field.as_base_widget())
        .collect::<Vec<_>>();
    let multiline = columns.iter().position(|column| *column == "notes");
    if account {
        for (index, captions, values) in [
            (2, "Kasir|Gudang|Admin", vec!["KASIR", "GUDANG", "ADMIN"]),
            (3, "Aktif|Nonaktif", vec!["1", "0"]),
        ] {
            let mut field = inputs[index].clone();
            field.hide();
            let mut choice = Choice::new(field.x(), field.y(), field.w(), field.h(), None);
            style_choice(&mut choice);
            choice.add_choice(captions);
            choice.set_value(
                values
                    .iter()
                    .position(|value| *value == field.value())
                    .map(|index| index as i32)
                    .unwrap_or(-1),
            );
            focus_fields[index] = choice.as_base_widget();
            choice.set_callback(move |choice| {
                if let Some(value) = values.get(choice.value() as usize) {
                    field.set_value(value);
                }
            });
        }
        let mut password = input(
            24,
            20 + labels.len() as i32 * 76,
            612,
            if existing.is_some() {
                "Password baru (kosong berarti tetap)"
            } else {
                "Password (minimal 8 karakter)"
            },
            "",
        );
        password.set_type(InputType::Secret);
        focus_fields.push(password.as_base_widget());
        inputs.push(password);
    }
    let mut status = text(24, height - 102, 612, 28, "", 12, false);
    let mut save = button(24, height - 56, 200, "Simpan [F3]", true);
    let mut cancel = button(240, height - 56, 120, "Batal [Esc]", false);
    let mut w = win.clone();
    cancel.set_callback(move |_| close_modal(&mut w));
    let mut w = win.clone();
    save.set_callback(move |_|{
        let result=(||->Result<(),String>{
            let mut values=inputs.iter().take(columns.len()).map(|i|i.value().trim().to_string()).collect::<Vec<_>>();
            if table=="suppliers"{if values[1].is_empty(){return Err("Nama suplier wajib diisi".into());}if values[0].is_empty(){let value:u64=pool.get_conn().and_then(|mut c|c.query_first("SELECT UUID_SHORT()")).map_err(|e|e.to_string())?.ok_or("Kode tidak dapat dibuat")?;values[0]=format!("SUP-{value}");}}
            else if values.first().map(|s|s.is_empty()).unwrap_or(true){return Err("Nama / username wajib diisi".into());}
            if account{
                if values[1].is_empty()||!matches!(values[2].as_str(),"ADMIN"|"KASIR"|"GUDANG")||!matches!(values[3].as_str(),"0"|"1"){return Err("Isi nama lengkap, pilih hak akses dan status akun".into());}
            }
            let mut conn=pool.get_conn().map_err(|e|e.to_string())?;
            let mut tx=conn.start_transaction(mysql::TxOpts::default()).map_err(|e|e.to_string())?;
            let role=db::operations::lock_operator(&mut tx,user.id).map_err(|e|e.to_string())?;
            if account&&!role.eq_ignore_ascii_case("ADMIN"){return Err("Akun karyawan hanya dapat diubah Admin".into());}
            let mut columns=columns.clone();let mut params=values.iter().map(|v|Value::from(v.as_str())).collect::<Vec<_>>();
            if account{
                let password=inputs.last().unwrap().value();
                if existing.is_none()||!password.is_empty(){if !(8..=72).contains(&password.len()){return Err("Password harus 8–72 byte".into());}columns.push("password_hash");params.push(Value::from(bcrypt::hash(password,12).map_err(|e|e.to_string())?));}
                if let Some(row)=&existing{
                    if values[2]!="ADMIN"||values[3]!="1"{
                        let admins:Vec<i32>=tx.query("SELECT id FROM users WHERE role='ADMIN' AND is_active=1 ORDER BY id FOR UPDATE").map_err(|e|e.to_string())?;
                        let id=row[0].parse::<i32>().map_err(|_|"Akun tidak valid")?;
                        if admins.contains(&id)&&admins.len()<=1{return Err("Minimal satu admin harus tetap aktif".into());}
                    }
                }
            }
            let sql=if let Some(row)=&existing{params.push(Value::from(row[0].as_str()));format!("UPDATE {table} SET {} WHERE id=?",columns.iter().map(|c|format!("{c}=?")).collect::<Vec<_>>().join(","))}
                else{format!("INSERT INTO {table} ({}) VALUES ({})",columns.join(","),vec!["?";columns.len()].join(","))};
            tx.exec_drop(sql,params).map_err(|e|e.to_string())?;tx.commit().map_err(|e|e.to_string())
        })();match result{Ok(())=>{updated();close_modal(&mut w);},Err(e)=>status.set_label(&format!("Simpan gagal: {e}"))}
    });
    let mut initial = focus_fields.first().cloned();
    win.handle(move |window, event| {
        if !matches!(event, Event::KeyDown | Event::Shortcut) {
            return false;
        }
        match fltk::app::event_key() {
            Key::Escape => {
                close_modal(window);
                true
            }
            Key::F3 => {
                save.do_callback();
                true
            }
            Key::Enter | Key::KPEnter if event == Event::KeyDown => {
                if save.has_focus() {
                    save.do_callback();
                } else if cancel.has_focus() {
                    cancel.do_callback();
                } else if let Some(index) = focus_fields.iter().position(|field| field.has_focus())
                {
                    if Some(index) == multiline {
                        return false;
                    }
                    if let Some(mut next) = focus_fields.get(index + 1).cloned() {
                        let _ = next.take_focus();
                    } else {
                        let _ = save.take_focus();
                    }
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
    if let Some(field) = &mut initial {
        let _ = field.take_focus();
    }
}

impl MasterSimpleView {
    fn build(
        pool: Option<Pool>,
        table: &'static str,
        title: &str,
        columns: Vec<&'static str>,
        labels: Vec<&'static str>,
        user: User,
    ) -> Self {
        let mut win = Window::new(0, 108, 1200, 612, None);
        win.set_color(T::BG_APP);
        page_header(
            title,
            if table == "users" {
                "Kelola akun login. Enter edit pilihan · F1 tambah · F5 muat ulang."
            } else {
                "Cari seluruh master dan pilih status. Enter edit · F1 tambah · F5 muat ulang."
            },
        );
        let mut search = input(
            28,
            88,
            540,
            if table == "users" {
                "Cari username / nama"
            } else {
                "Cari nama / kode / telepon"
            },
            "",
        );
        search.set_trigger(CallbackTrigger::EnterKeyAlways);
        text(588, 88, 176, 18, "Status data", 12, false);
        let mut active = Choice::new(588, 112, 176, 34, None);
        style_choice(&mut active);
        active.add_choice("Aktif|Nonaktif|Semua");
        active.set_value(0);
        let mut refresh = button(780, 112, 148, "Muat ulang [F5]", false);
        let mut add = button(
            984,
            24,
            188,
            if table == "users" {
                "Tambah akun [F1]"
            } else {
                "Tambah [F1]"
            },
            true,
        );
        let mut edit = button(28, 552, 176, "Edit [Enter]", false);
        let mut deactivate = button(220, 552, 140, "Nonaktifkan", false);
        let mut activate = button(376, 552, 124, "Aktifkan", false);
        let mut prev = button(920, 552, 44, "<", false);
        let mut paging = text(980, 552, 132, 34, "1/1", 12, false);
        let mut next = button(1128, 552, 44, ">", false);
        let page = Rc::new(Cell::new(0usize));
        let pages = Rc::new(Cell::new(1usize));
        let mut headers = vec!["ID"];
        headers.extend(
            labels
                .iter()
                .map(|label| label.split(" (").next().unwrap_or(label)),
        );
        if !columns.contains(&"is_active") {
            headers.push("Status");
        }
        let mut grid = Grid::new(28, 166, 1144, 358, &headers);
        grid.table.set_col_width(0, 0);
        let status = text(28, 592, 1144, 18, "", 12, false);
        if pool.is_none() || (table == "users" && !user.is_admin()) {
            for action in [&mut add, &mut edit, &mut deactivate, &mut activate] {
                disable(action);
            }
        }
        let update = {
            let pool = pool.clone();
            let columns = columns.clone();
            let mut grid = grid.clone();
            let mut status = status.clone();
            let search = search.clone();
            let active = active.clone();
            let page = page.clone();
            let pages = pages.clone();
            let mut prev = prev.clone();
            let mut next = next.clone();
            move || {
                let result = if let Some(pool) = &pool {
                    master_rows(
                        pool,
                        table,
                        &columns,
                        &search.value(),
                        active.value(),
                        Some(page.get()),
                    )
                } else {
                    let mut data = db::demo::master_rows(table);
                    if table == "suppliers" {
                        data = data
                            .into_iter()
                            .map(|row| {
                                vec![
                                    row[0].clone(),
                                    format!("SUP-{}", row[0]),
                                    row[1].clone(),
                                    row[2].clone(),
                                    row[3].clone(),
                                    String::new(),
                                    String::new(),
                                    String::new(),
                                ]
                            })
                            .collect();
                    }
                    if !columns.contains(&"is_active") {
                        for row in &mut data {
                            row.push("1".into());
                        }
                    }
                    let query = search.value().trim().to_lowercase();
                    let data = data
                        .into_iter()
                        .filter(|row| {
                            (active.value() == 2
                                || row.last().map(String::as_str)
                                    == Some(if active.value() == 1 { "0" } else { "1" }))
                                && row
                                    .iter()
                                    .skip(1)
                                    .take(columns.len())
                                    .any(|value| value.to_lowercase().contains(&query))
                        })
                        .collect::<Vec<_>>();
                    let count = data.len();
                    let current = page.get().min(count.saturating_sub(1) / PAGE_SIZE);
                    Ok((
                        data.into_iter()
                            .skip(current * PAGE_SIZE)
                            .take(PAGE_SIZE)
                            .collect(),
                        count,
                        current,
                    ))
                };
                match result {
                    Ok((mut data, count, current)) => {
                        page.set(current);
                        let total = ((count + PAGE_SIZE - 1) / PAGE_SIZE).max(1);
                        pages.set(total);
                        if current == 0 {
                            prev.deactivate();
                        } else {
                            prev.activate();
                        }
                        if current + 1 >= total {
                            next.deactivate();
                        } else {
                            next.activate();
                        }
                        paging.set_label(&format!("{}/{}", current + 1, total));
                        for row in &mut data {
                            if let Some(value) = row.last_mut() {
                                *value = if value == "1" {
                                    "Aktif".into()
                                } else {
                                    "Nonaktif".into()
                                };
                            }
                        }
                        status.set_label(&format!("{count} hasil · {PAGE_SIZE} per halaman"));
                        grid.set(data);
                        grid.select_first();
                    }
                    Err(error) => {
                        grid.set(vec![]);
                        status.set_label(&format!("Data gagal dimuat: {error}"));
                    }
                }
            }
        };
        let mut reload = update.clone();
        refresh.set_callback(move |_| reload());
        let mut reload = update.clone();
        let current = page.clone();
        let mut table_focus = grid.table.clone();
        search.set_callback(move |_| {
            current.set(0);
            reload();
            let _ = table_focus.take_focus();
        });
        let mut reload = update.clone();
        let current = page.clone();
        active.set_callback(move |_| {
            current.set(0);
            reload();
        });
        let current = page.clone();
        let mut reload = update.clone();
        prev.set_callback(move |_| {
            current.set(current.get().saturating_sub(1));
            reload();
        });
        let current = page.clone();
        let total = pages.clone();
        let mut reload = update.clone();
        next.set_callback(move |_| {
            current.set((current.get() + 1).min(total.get().saturating_sub(1)));
            reload();
        });
        let connection = pool.clone();
        let cols = columns.clone();
        let lbl = labels.clone();
        let reload = update.clone();
        let operator = user.clone();
        add.set_callback(move |_| {
            if let Some(pool) = &connection {
                editor(
                    pool.clone(),
                    table,
                    cols.clone(),
                    lbl.clone(),
                    None,
                    operator.clone(),
                    reload.clone(),
                );
            }
        });
        let connection = pool.clone();
        let cols = columns.clone();
        let lbl = labels.clone();
        let reload = update.clone();
        let selected = grid.clone();
        let mut message = status.clone();
        let operator = user.clone();
        edit.set_callback(move |_| {
            if let Some(pool) = &connection {
                if let Some(row) = selected.selected() {
                    editor(
                        pool.clone(),
                        table,
                        cols.clone(),
                        lbl.clone(),
                        Some(row),
                        operator.clone(),
                        reload.clone(),
                    );
                } else {
                    message.set_label("Pilih satu baris pada tabel");
                }
            }
        });
        for (button, target_active) in [(&mut deactivate, false), (&mut activate, true)] {
            let connection = pool.clone();
            let selected = grid.clone();
            let mut message = status.clone();
            let mut reload = update.clone();
            let operator = user.id;
            button.set_callback(move |_| {
                let Some(pool) = &connection else {
                    return;
                };
                let Some(row) = selected.selected() else {
                    message.set_label("Pilih satu baris pada tabel");
                    return;
                };
                if row.last().map(String::as_str)
                    == Some(if target_active { "Aktif" } else { "Nonaktif" })
                {
                    message.set_label(if target_active {
                        "Data sudah aktif"
                    } else {
                        "Data sudah nonaktif"
                    });
                    return;
                }
                let action = if target_active {
                    "Aktifkan"
                } else {
                    "Nonaktifkan"
                };
                let name = row
                    .get(if table == "suppliers" { 2 } else { 1 })
                    .map(String::as_str)
                    .unwrap_or("data");
                if fltk::dialog::choice2_default(
                    &format!("{action} {name}? Riwayat transaksi tetap tersimpan."),
                    "Batal",
                    action,
                    "",
                ) != Some(1)
                {
                    return;
                }
                match set_master_active(pool, table, &row[0], target_active, operator) {
                    Ok(()) => reload(),
                    Err(error) => message.set_label(&format!("Status gagal diubah: {error}")),
                }
            });
        }
        if table == "suppliers" {
            let mut export = button(516, 552, 152, "Ekspor Excel", false);
            let mut import = button(684, 552, 220, "Impor suplier baru", false);
            import.set_tooltip("Impor hanya menambah suplier baru. Kode yang sudah ada membatalkan seluruh impor; perubahan data dilakukan melalui Edit.");
            if pool.is_none() {
                disable(&mut import);
            }
            let connection = pool.clone();
            let cols = columns.clone();
            let filter_search = search.clone();
            let filter_active = active.clone();
            let mut message = status.clone();
            let demo = grid.rows.clone();
            export.set_callback(move |_| {
                if let Some(path) =
                    save_path("Ekspor seluruh hasil filter suplier", "Excel\t*.xlsx")
                {
                    let result = (|| -> Result<(), String> {
                        let data = if let Some(pool) = &connection {
                            master_rows(
                                pool,
                                table,
                                &cols,
                                &filter_search.value(),
                                filter_active.value(),
                                None,
                            )?
                            .0
                        } else {
                            demo.borrow().clone()
                        };
                        let rows = data
                            .into_iter()
                            .map(|row| row[1..=cols.len()].to_vec())
                            .collect::<Vec<_>>();
                        crate::services::excel::export_rows(
                            &[
                                "Kode",
                                "Nama",
                                "Telepon",
                                "Alamat",
                                "Email",
                                "Rekening",
                                "Keterangan",
                            ],
                            &rows,
                            &path,
                        )
                    })();
                    match result {
                        Ok(()) => message.set_label("Seluruh hasil filter suplier diekspor"),
                        Err(error) => message.set_label(&error),
                    }
                }
            });
            let connection = pool.clone();
            let mut message = status.clone();
            let mut reload = update.clone();
            let operator = user.id;
            import.set_callback(move |_| {
                let Some(pool) = &connection else {
                    return;
                };
                let mut chooser =
                    fltk::dialog::NativeFileChooser::new(fltk::dialog::FileDialogType::BrowseFile);
                chooser.set_title("Impor suplier baru (kode belum terdaftar)");
                chooser.set_filter("Excel\t*.{xlsx,xls}");
                chooser.show();
                let path = chooser.filename();
                if path.as_os_str().is_empty() {
                    return;
                }
                let result = crate::services::excel::supplier_rows(&path).and_then(|rows| {
                    db::import_suppliers_for_operator(pool, &rows, operator)
                        .map_err(|error| error.to_string())
                });
                match result {
                    Ok(()) => {
                        reload();
                        message.set_label("Suplier baru diimpor");
                    }
                    Err(error) => message
                        .set_label(&format!("Impor dibatalkan (hanya suplier baru): {error}")),
                }
            });
        }
        let mut reload = update.clone();
        let selection = grid.selection.clone();
        let mut edit_key = edit.clone();
        grid.table.handle(move |table, event| {
            if select_rows(table, event, &selection) {
                return true;
            }
            if event == Event::KeyDown
                && matches!(fltk::app::event_key(), Key::Enter | Key::KPEnter)
                && edit_key.active_r()
            {
                edit_key.do_callback();
                return true;
            }
            false
        });
        let mut table_focus = grid.table.clone();
        win.handle(move |_, event| {
            if event == Event::Show {
                reload();
                let _ = table_focus.take_focus();
                return false;
            }
            if !matches!(event, Event::KeyDown | Event::Shortcut) {
                return false;
            }
            match fltk::app::event_key() {
                Key::F1 if add.active_r() => {
                    add.do_callback();
                    true
                }
                Key::F5 => {
                    refresh.do_callback();
                    true
                }
                Key::Enter | Key::KPEnter
                    if event == Event::KeyDown && table_focus.has_focus() && edit.active_r() =>
                {
                    edit.do_callback();
                    true
                }
                _ => false,
            }
        });
        let mut reload = update;
        reload();
        win.end();
        Self { win }
    }
    pub fn suplier(pool: Option<Pool>, user: User) -> Self {
        Self::build(
            pool,
            "suppliers",
            "Suplier",
            vec![
                "code",
                "name",
                "phone",
                "address",
                "email",
                "bank_account",
                "notes",
            ],
            vec![
                "Kode (kosong: otomatis)",
                "Nama suplier",
                "Telepon",
                "Alamat",
                "Email",
                "Rekening",
                "Keterangan",
            ],
            user,
        )
    }
    pub fn sales(pool: Option<Pool>, user: User) -> Self {
        Self::build(
            pool,
            "salespeople",
            "Sales",
            vec!["name", "phone", "address"],
            vec!["Nama Sales", "Telepon", "Alamat"],
            user,
        )
    }
    pub fn pelanggan(pool: Option<Pool>, user: User) -> Self {
        Self::build(
            pool,
            "customers",
            "Pelanggan / pasien",
            vec!["name", "phone", "address"],
            vec!["Nama pelanggan", "Telepon", "Alamat"],
            user,
        )
    }

    pub fn karyawan(pool: Option<Pool>, user: User) -> Self {
        Self::build(
            pool,
            "users",
            "Akun karyawan",
            vec!["username", "full_name", "role", "is_active"],
            vec!["Username", "Nama lengkap", "Hak akses", "Status akun"],
            user,
        )
    }
}
