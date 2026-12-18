use crate::models::{Product, ProductBatch, ProductUnit, Sale, User};
use mysql::prelude::*;
use mysql::*;

pub fn input_error(message: &str) -> Error {
    Error::IoError(std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        message,
    ))
}

pub fn authenticate_user(pool: &Pool, username: &str, password: &str) -> Result<Option<User>> {
    let mut conn = pool.get_conn()?;
    let query = "SELECT id, username, full_name, role, password_hash FROM users WHERE username = :u AND is_active = 1 LIMIT 1";
    let res: Option<(i32, String, String, String, String)> = conn.exec_first(
        query,
        params! {
            "u" => username,
        },
    )?;

    if let Some((id, uname, fname, role, hash)) = res {
        let legacy = !hash.starts_with("$2");
        let valid = if legacy {
            hash == password
        } else {
            password.len() <= 72 && bcrypt::verify(password, &hash).unwrap_or(false)
        };
        if !valid {
            return Ok(None);
        }
        if legacy && password.len() <= 72 {
            let hash = bcrypt::hash(password, 12).map_err(|e| input_error(&e.to_string()))?;
            conn.exec_drop(
                "UPDATE users SET password_hash=:hash WHERE id=:id",
                params! {"hash"=>hash,"id"=>id},
            )?;
        }
        Ok(Some(User {
            id,
            username: uname,
            full_name: fname,
            role,
        }))
    } else {
        Ok(None)
    }
}

type ProductRow = (
    i32,
    String,
    String,
    Option<String>,
    Option<i32>,
    String,
    i32,
    f64,
    i8,
    String,
);

pub fn get_products(pool: &Pool, search: Option<&str>) -> Result<Vec<Product>> {
    let mut conn = pool.get_conn()?;
    let pattern = format!("%{}%", search.unwrap_or("").trim());
    let rows: Vec<(i32, String, String, Option<String>, Option<i32>, String, i32, f64, i8, String)> = conn.exec(
        "SELECT id,code,name,category,supplier_id,base_unit,min_stock,buy_price,is_active,purchase_unit FROM products WHERE is_active=1 AND (code LIKE :search OR name LIKE :search) ORDER BY (code=:exact) DESC,name LIMIT 200",
        params!{"search"=>pattern,"exact"=>search.unwrap_or("").trim()})?;
    hydrate_products(&mut conn, rows)
}

pub fn get_product_by_id(pool: &Pool, id: i32) -> Result<Option<Product>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<ProductRow> = conn.exec("SELECT id,code,name,category,supplier_id,base_unit,min_stock,buy_price,is_active,purchase_unit FROM products WHERE id=:id AND is_active=1", params! {"id"=>id})?;
    Ok(hydrate_products(&mut conn, rows)?.pop())
}

fn hydrate_products(conn: &mut PooledConn, rows: Vec<ProductRow>) -> Result<Vec<Product>> {
    let mut products = Vec::with_capacity(rows.len());

    for (id, code, name, cat, sup_id, base_unit, min_stock, buy_price, is_active, purchase_unit) in
        rows
    {
        // Ambil units
        let units_sql = format!(
            "SELECT id, unit_name, conversion_qty, sell_price FROM product_units WHERE product_id = {}",
            id
        );
        let u_rows: Vec<(i32, String, i32, f64)> = conn.query(units_sql)?;
        let units: Vec<ProductUnit> = u_rows
            .into_iter()
            .map(|(uid, uname, conv, sp)| ProductUnit {
                id: uid,
                product_id: id,
                unit_name: uname,
                conversion_qty: conv,
                sell_price: sp,
            })
            .collect();

        // Ambil batches & hitung total stock
        let batches_sql = format!(
            "SELECT id, COALESCE(batch_no,''), DATE_FORMAT(expired_date, '%Y-%m-%d'), stock, buy_price \
             FROM product_batches WHERE product_id = {} AND stock > 0 ORDER BY expired_date ASC",
            id
        );
        let b_rows: Vec<(i32, String, Option<String>, i32, f64)> = conn.query(batches_sql)?;
        let mut total_stock = 0;
        let batches: Vec<ProductBatch> = b_rows
            .into_iter()
            .map(|(bid, bno, exp, st, bp)| {
                total_stock += st;
                ProductBatch {
                    id: bid,
                    product_id: id,
                    batch_no: bno,
                    expired_date: exp,
                    stock: st,
                    buy_price: bp,
                }
            })
            .collect();

        products.push(Product {
            id,
            code,
            name,
            category: cat.unwrap_or_else(|| "Umum".to_string()),
            supplier_id: sup_id,
            purchase_unit: if purchase_unit.is_empty() {
                base_unit.clone()
            } else {
                purchase_unit
            },
            base_unit,
            min_stock,
            buy_price,
            is_active: is_active == 1,
            total_stock,
            units,
            batches,
        });
    }

    Ok(products)
}

pub fn view_products(
    pool: Option<&Pool>,
    search: Option<&str>,
) -> std::result::Result<Vec<Product>, String> {
    if let Some(pool) = pool {
        return get_products(pool, search).map_err(|e| e.to_string());
    }
    let query = search.unwrap_or("").trim().to_lowercase();
    let mut products = super::demo::products()
        .into_iter()
        .filter(|p| {
            p.name.to_lowercase().contains(&query) || p.code.to_lowercase().contains(&query)
        })
        .collect::<Vec<_>>();
    products.sort_by_key(|p| p.code.to_lowercase() != query);
    Ok(products)
}

/// Generate on the shared database server so LAN clients use the same source.
pub fn generate_product_code(pool: &Pool) -> Result<String> {
    let mut conn = pool.get_conn()?;
    for _ in 0..3 {
        let value: u64 = conn
            .query_first("SELECT UUID_SHORT()")?
            .ok_or_else(|| input_error("Tidak dapat membuat barcode"))?;
        let code = format!("{value:020}");
        let existing: Option<i32> = conn.exec_first(
            "SELECT id FROM products WHERE code=:code",
            params! {"code"=>&code},
        )?;
        if existing.is_none() {
            return Ok(code);
        }
    }
    Err(input_error("Barcode sudah digunakan. Coba buat lagi."))
}

#[cfg(test)]
pub fn update_product_barcode(pool: &Pool, id: i32, code: &str) -> Result<()> {
    update_product_barcode_with_operator(pool, id, code, None)
}

pub fn update_product_barcode_for_operator(pool: &Pool, id: i32, code: &str, operator: i32) -> Result<()> {
    update_product_barcode_with_operator(pool, id, code, Some(operator))
}

fn update_product_barcode_with_operator(pool: &Pool, id: i32, code: &str, operator: Option<i32>) -> Result<()> {
    let code = code.trim();
    crate::services::barcode::validate_code(code).map_err(|e| input_error(&e))?;
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    if let Some(operator) = operator { super::operations::lock_operator(&mut tx, operator)?; }
    let existing: Option<i32> = tx.exec_first(
        "SELECT id FROM products WHERE id=:id FOR UPDATE",
        params! {"id"=>id},
    )?;
    if existing.is_none() {
        return Err(input_error("Obat tidak ditemukan"));
    }
    tx.exec_drop(
        "UPDATE products SET code=:code WHERE id=:id",
        params! {"code"=>code,"id"=>id},
    )
    .map_err(|e| match e {
        Error::MySqlError(ref error) if error.code == 1062 => {
            input_error("Barcode sudah digunakan obat lain")
        }
        _ => e,
    })?;
    tx.commit()
}

/// Eksekusi transaksi penjualan dengan FEFO (First Expired First Out)
pub fn execute_sale_transaction_fefo(pool: &Pool, sale: Sale) -> Result<String> {
    save_sale_fefo(pool, sale).map(|sale| sale.invoice_no)
}

pub fn save_sale_fefo(pool: &Pool, mut sale: Sale) -> Result<Sale> {
    super::operations::validate_sale(&sale).map_err(|e| input_error(&e))?;
    if sale.sale_date.is_empty() {
        sale.sale_date = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    }
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    super::cash::touch_day(
        &mut tx,
        sale.sale_date.split_whitespace().next().unwrap_or_default(),
    )?;
    super::operations::lock_operator(&mut tx, sale.operator_id)?;

    // 1. Simpan Header Sales
    tx.exec_drop(
        "INSERT INTO sales (invoice_no, payment_type, due_date, customer_id, doctor_id, operator_id, sale_date, salesperson_id, shipping, \
         subtotal, discount, grand_total, paid_amount, change_amount, total_profit) \
         VALUES (:inv, :pt, :dd, :cid, :did, :op, :date, :salesperson, :shipping, :sub, :disc, :gt, :paid, :change, :prof)",
        params! {
            "inv" => &sale.invoice_no,
            "pt" => &sale.payment_type,
            "dd" => &sale.due_date,
            "cid" => sale.customer_id,
            "did" => sale.doctor_id,
            "op" => sale.operator_id,
            "date" => &sale.sale_date,
            "salesperson" => sale.salesperson_id,
            "shipping" => sale.shipping,
            "sub" => sale.subtotal,
            "disc" => sale.discount,
            "gt" => sale.grand_total,
            "paid" => sale.paid_amount,
            "change" => sale.change_amount,
            "prof" => sale.total_profit,
        },
    )?;

    let sale_id: i32 = tx.last_insert_id().unwrap_or(0) as i32;
    sale.id = sale_id;
    let mut total_profit = 0.0;

    // 2. Proses tiap item belanja
    for item in &mut sale.items {
        let product: Option<(i32, String, String)> = tx.exec_first(
            "SELECT id,code,name FROM products WHERE id=:pid AND is_active=1 FOR UPDATE",
            params! {"pid"=>item.product_id},
        )?;
        let (_, code, name) =
            product.ok_or_else(|| input_error("Obat tidak aktif atau tidak ditemukan"))?;
        item.product_code = code;
        item.product_name = name;
        let unit:Option<i32>=tx.exec_first("SELECT conversion_qty FROM product_units WHERE product_id=:pid AND unit_name=:unit LIMIT 1",params!{"pid"=>item.product_id,"unit"=>&item.unit_name})?;
        if unit != Some(item.conversion_qty) {
            return Err(input_error(
                "Satuan atau konversi telah berubah. Tambahkan ulang obat.",
            ));
        }
        tx.exec_drop(
            "INSERT INTO sale_items (sale_id, product_id, product_code_snapshot, product_name_snapshot, unit_name, qty, conversion_qty, qty_in_base, sell_price, discount, subtotal) \
             VALUES (:sid, :pid, :code, :name, :uname, :q, :conv, :qbase, :sp, :disc, :sub)",
            params! {
                "sid" => sale_id,
                "pid" => item.product_id,
                "code" => &item.product_code,
                "name" => &item.product_name,
                "uname" => &item.unit_name,
                "q" => item.qty,
                "conv" => item.conversion_qty,
                "qbase" => item.qty_in_base,
                "sp" => item.sell_price,
                "disc" => item.discount,
                "sub" => item.subtotal,
            },
        )?;

        let sale_item_id: i32 = tx.last_insert_id().unwrap_or(0) as i32;
        item.id = sale_item_id;
        item.sale_id = sale_id;
        let mut needed_qty = item.qty_in_base;

        // Ambil batch dengan kriteria FEFO (expired_date ASC) dengan SELECT FOR UPDATE
        let batch_rows: Vec<(i32, String, i32, f64)> = tx.exec(
            "SELECT id, COALESCE(batch_no,''), stock, buy_price FROM product_batches \
             WHERE product_id = :pid AND stock > 0 AND (expired_date IS NULL OR expired_date > CURRENT_DATE) \
             ORDER BY expired_date IS NULL, expired_date ASC, id ASC FOR UPDATE",
            params! { "pid" => item.product_id },
        )?;

        for (batch_id, _batch_no, stock, buy_price) in batch_rows {
            if needed_qty <= 0 {
                break;
            }

            let deduct = std::cmp::min(needed_qty, stock);
            let effective_price = item.subtotal / item.qty_in_base as f64;
            if effective_price + 0.001 < buy_price {
                return Err(input_error("Harga setelah diskon di bawah modal batch"));
            }
            needed_qty -= deduct;

            // Kurangi stok batch
            tx.exec_drop(
                "UPDATE product_batches SET stock = stock - :deduct WHERE id = :bid",
                params! { "deduct" => deduct, "bid" => batch_id },
            )?;

            // Simpan rincian pemotongan batch
            tx.exec_drop(
                "INSERT INTO sale_item_batches (sale_item_id, batch_id, qty_deducted, buy_price_snapshot) \
                 VALUES (:siid, :bid, :deduct, :bp)",
                params! {
                    "siid" => sale_item_id,
                    "bid" => batch_id,
                    "deduct" => deduct,
                    "bp" => buy_price,
                },
            )?;

            // Hitung profit
            let modal = deduct as f64 * buy_price;
            let jual_proporsi = (deduct as f64 / item.qty_in_base as f64) * item.subtotal;
            total_profit += jual_proporsi - modal;
        }

        if needed_qty > 0 {
            return Err(input_error(&format!(
                "Stok layak jual '{}' tidak cukup. Transaksi dibatalkan",
                item.product_name
            )));
        }

        // Catat Kartu Stok
        tx.exec_drop(
            "INSERT INTO stock_cards (product_id, ref_type, ref_no, qty_in, qty_out, balance_after, operator_id) \
             SELECT :pid, 'PENJUALAN', :inv, 0, :qout, COALESCE(SUM(stock), 0), :op \
             FROM product_batches WHERE product_id = :pid",
            params! {
                "pid" => item.product_id,
                "inv" => &sale.invoice_no,
                "qout" => item.qty_in_base,
                "op" => sale.operator_id,
            },
        )?;
    }

    // Update total profit di sales
    sale.total_profit = total_profit - sale.discount + sale.shipping;
    tx.exec_drop(
        "UPDATE sales SET total_profit = :prof WHERE id = :sid",
        params! { "prof" => sale.total_profit, "sid" => sale_id },
    )?;

    super::operations::consume_pending(&mut tx, sale.operator_id, false, &sale.invoice_no, None)?;
    tx.commit()?;
    Ok(sale)
}

/// Inisialisasi otomatis tabel database langsung dari schema.sql (DRY: Single Source of Truth)
pub fn auto_migrate(pool: &Pool) -> Result<()> {
    let mut conn = pool.get_conn()?;
    const SCHEMA_SQL: &str = include_str!("../../sql/schema.sql");
    const SEED_SQL: &str = include_str!("../../sql/seed.sql");

    for sql in [SCHEMA_SQL] {
        for stmt in sql.split(';') {
            let clean = stmt
                .lines()
                .filter(|line| {
                    !line.trim_start().starts_with("--") && !line.trim_start().starts_with('#')
                })
                .collect::<Vec<_>>()
                .join("\n");
            let trimmed = clean.trim();
            if !trimmed.is_empty()
                && !trimmed.starts_with("CREATE DATABASE")
                && !trimmed.starts_with("USE ")
            {
                conn.query_drop(trimmed)?;
            }
        }
    }

    for (table, column, definition) in [
        (
            "purchases",
            "payment_type",
            "ENUM('TUNAI','KREDIT') NOT NULL DEFAULT 'TUNAI'",
        ),
        ("purchases", "due_date", "DATE NULL"),
        (
            "purchases",
            "paid_amount",
            "DECIMAL(15,2) NOT NULL DEFAULT 0",
        ),
        ("purchases", "discount", "DECIMAL(15,2) NOT NULL DEFAULT 0"),
        (
            "purchases",
            "tax_percent",
            "DECIMAL(5,2) NOT NULL DEFAULT 0",
        ),
        ("purchase_items", "batch_id", "INT NULL"),
        ("purchase_items", "unit_name", "VARCHAR(30) NULL"),
        (
            "products",
            "purchase_unit",
            "VARCHAR(30) NOT NULL DEFAULT ''",
        ),
        ("suppliers", "code", "VARCHAR(50) NOT NULL DEFAULT ''"),
        ("suppliers", "email", "VARCHAR(150) NOT NULL DEFAULT ''"),
        (
            "suppliers",
            "bank_account",
            "VARCHAR(150) NOT NULL DEFAULT ''",
        ),
        ("suppliers", "notes", "TEXT NULL"),
        ("sales", "salesperson_id", "INT NULL"),
        ("sales", "shipping", "DECIMAL(15,2) NOT NULL DEFAULT 0"),
        ("sale_items", "product_code_snapshot", "VARCHAR(50) NULL"),
        ("sale_items", "product_name_snapshot", "VARCHAR(150) NULL"),
        ("customers", "is_active", "TINYINT(1) NOT NULL DEFAULT 1"),
        ("doctors", "is_active", "TINYINT(1) NOT NULL DEFAULT 1"),
        ("stock_cards", "operator_id", "INT NULL"),
        ("product_batches", "quarantine_stock", "INT NOT NULL DEFAULT 0"),
        ("stock_cards", "quarantine_in", "INT NOT NULL DEFAULT 0"),
        ("stock_cards", "quarantine_out", "INT NOT NULL DEFAULT 0"),
        ("purchase_items", "product_code_snapshot", "VARCHAR(50) NULL"),
        ("purchase_items", "product_name_snapshot", "VARCHAR(150) NULL"),
        ("returns", "refund_due", "DECIMAL(15,2) NOT NULL DEFAULT 0"),
    ] {
        let exists: Option<u64> = conn.exec_first(
            "SELECT COUNT(*) FROM information_schema.columns WHERE table_schema=DATABASE() AND table_name=:t AND column_name=:c",
            params! {"t"=>table,"c"=>column})?;
        if exists == Some(0) {
            conn.query_drop(format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition}"
            ))?;
            if table == "purchases" && column == "paid_amount" {
                conn.query_drop(
                    "UPDATE purchases SET paid_amount=total_amount WHERE payment_type='TUNAI'",
                )?;
            }
        }
    }
    conn.query_drop("UPDATE purchase_items i JOIN products p ON p.id=i.product_id SET i.product_code_snapshot=COALESCE(i.product_code_snapshot,p.code),i.product_name_snapshot=COALESCE(i.product_name_snapshot,p.name) WHERE i.product_code_snapshot IS NULL OR i.product_name_snapshot IS NULL")?;
    let users: u64 = conn.query_first("SELECT COUNT(*) FROM users")?.unwrap_or(0);
    if users == 0 {
        for stmt in SEED_SQL.split(';') {
            let clean = stmt
                .lines()
                .filter(|l| !l.trim_start().starts_with("--"))
                .collect::<Vec<_>>()
                .join("\n");
            let clean = clean.trim();
            if !clean.is_empty() && !clean.starts_with("USE ") {
                conn.query_drop(clean)?;
            }
        }
    }

    conn.query_drop("UPDATE suppliers SET code=CONCAT('SUP-',id) WHERE code=''")?;
    let foreign:Option<u64>=conn.query_first("SELECT COUNT(*) FROM information_schema.table_constraints WHERE table_schema=DATABASE() AND table_name='sales' AND constraint_name='fk_sales_salesperson'")?;
    if foreign == Some(0) {
        conn.query_drop("ALTER TABLE sales ADD CONSTRAINT fk_sales_salesperson FOREIGN KEY(salesperson_id) REFERENCES salespeople(id) ON DELETE SET NULL")?;
    }
    let index:Option<u64>=conn.query_first("SELECT COUNT(*) FROM information_schema.statistics WHERE table_schema=DATABASE() AND table_name='suppliers' AND index_name='idx_supplier_code'")?;
    if index == Some(0) {
        conn.query_drop("ALTER TABLE suppliers ADD UNIQUE INDEX idx_supplier_code(code)")?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct NewProductInput {
    pub code: String,
    pub name: String,
    pub category: String,
    pub supplier_id: Option<i32>,
    pub purchase_unit: String,
    pub base_unit: String,
    pub min_stock: i32,
    pub buy_price: f64,
    pub units: Vec<(String, i32, f64)>, // (unit_name, conversion_qty, sell_price)
    pub batch_no: String,
    pub expired_date: Option<String>,
    pub initial_stock: i32,
}

impl NewProductInput {
    pub fn validate(&self) -> Result<()> {
        crate::services::barcode::validate_code(self.code.trim()).map_err(|e| input_error(&e))?;
        if !self.units.iter().any(|(name,conversion,_)| name.trim().eq_ignore_ascii_case(self.base_unit.trim()) && *conversion==1) {
            return Err(input_error("Satuan dasar wajib terdaftar dengan isi 1"));
        }
        if self.code.trim().is_empty()
            || self.name.trim().is_empty()
            || self.base_unit.trim().is_empty()
            || self.min_stock < 0
            || self.initial_stock < 0
            || self.units.is_empty()
        {
            return Err(input_error("Kode, nama, satuan, dan stok wajib valid"));
        }
        super::operations::money(&self.buy_price.to_string()).map_err(|e| input_error(&e))?;
        let mut names = std::collections::BTreeSet::new();
        if !self
            .units
            .iter()
            .any(|u| u.0.eq_ignore_ascii_case(&self.purchase_unit))
        {
            return Err(input_error(
                "Satuan beli harus sesuai salah satu satuan obat",
            ));
        }
        for (name, conversion, price) in &self.units {
            if name.trim().is_empty() || *conversion <= 0 || !names.insert(name.to_lowercase()) {
                return Err(input_error("Nama satuan harus unik dan konversi positif"));
            }
            super::operations::money(&price.to_string()).map_err(|e| input_error(&e))?;
        }
        if let Some(expiry) = &self.expired_date {
            super::operations::date(expiry).map_err(|e| input_error(&e))?;
        }
        Ok(())
    }
}

#[derive(Default, Clone)]
pub struct ProductFilter {
    pub search: String,
    pub category: String,
    pub supplier_id: i32,
    pub purchase_unit: String,
    pub stock: i32,
    pub expiry: i32,
    pub page: usize,
    pub active: i32,
}

pub fn product_page(
    pool: Option<&Pool>,
    filter: &ProductFilter,
) -> std::result::Result<(Vec<Product>, usize), String> {
    let f = filter;
    if let Some(pool) = pool {
        let mut conn = pool.get_conn().map_err(|e| e.to_string())?;
        let stock="COALESCE((SELECT SUM(b.stock) FROM product_batches b WHERE b.product_id=p.id AND b.stock>0),0)";
        let condition=format!("(:active=2 OR p.is_active=IF(:active=1,0,1)) AND (p.code LIKE :search OR p.name LIKE :search) AND (:category='' OR p.category=:category) AND (:supplier=0 OR p.supplier_id=:supplier) AND (:unit='' OR COALESCE(NULLIF(p.purchase_unit,''),p.base_unit)=:unit) AND (:stock=0 OR (:stock=1 AND {stock}>0) OR (:stock=2 AND {stock}>0 AND {stock}<=p.min_stock) OR (:stock=3 AND {stock}=0)) AND (:expiry=0 OR (:expiry=1 AND EXISTS(SELECT 1 FROM product_batches b WHERE b.product_id=p.id AND b.stock>0 AND b.expired_date<=CURRENT_DATE)) OR (:expiry=2 AND EXISTS(SELECT 1 FROM product_batches b WHERE b.product_id=p.id AND b.stock>0 AND b.expired_date>CURRENT_DATE AND b.expired_date<=DATE_ADD(CURRENT_DATE,INTERVAL 30 DAY))))");
        let params = params! {"search"=>format!("%{}%",f.search.trim()),"category"=>&f.category,"supplier"=>f.supplier_id,"unit"=>&f.purchase_unit,"stock"=>f.stock,"expiry"=>f.expiry,"active"=>f.active};
        let count: usize = conn
            .exec_first(
                format!("SELECT COUNT(*) FROM products p WHERE {condition}"),
                params.clone(),
            )
            .map_err(|e| e.to_string())?
            .unwrap_or(0);
        let offset = f.page.min(count.saturating_sub(1) / 100) * 100;
        let rows:Vec<ProductRow>=conn.exec(format!("SELECT p.id,p.code,p.name,p.category,p.supplier_id,p.base_unit,p.min_stock,p.buy_price,p.is_active,p.purchase_unit FROM products p WHERE {condition} ORDER BY p.name,p.id LIMIT 100 OFFSET {offset}"),params).map_err(|e|e.to_string())?;
        return hydrate_products(&mut conn, rows)
            .map(|rows| (rows, count))
            .map_err(|e| e.to_string());
    }
    let today = chrono::Local::now().date_naive().to_string();
    let soon = (chrono::Local::now().date_naive() + chrono::Duration::days(30)).to_string();
    let search = f.search.to_lowercase();
    let all = super::demo::products()
        .into_iter()
        .filter(|p| {
            (f.active == 2 || p.is_active == (f.active != 1))
                && (p.code.to_lowercase().contains(&search) || p.name.to_lowercase().contains(&search))
                && (f.category.is_empty() || p.category == f.category)
                && (f.supplier_id == 0 || p.supplier_id == Some(f.supplier_id))
                && (f.purchase_unit.is_empty() || p.purchase_unit == f.purchase_unit)
                && match f.stock {
                    1 => p.total_stock > 0,
                    2 => p.total_stock > 0 && p.total_stock <= p.min_stock,
                    3 => p.total_stock == 0,
                    _ => true,
                }
        })
        .filter(|p| match f.expiry {
            1 => p.batches.iter().any(|b| {
                b.expired_date
                    .as_deref()
                    .map(|d| d <= today.as_str())
                    .unwrap_or(false)
            }),
            2 => p.batches.iter().any(|b| {
                b.expired_date
                    .as_deref()
                    .map(|d| d > today.as_str() && d <= soon.as_str())
                    .unwrap_or(false)
            }),
            _ => true,
        })
        .collect::<Vec<_>>();
    let count = all.len();
    let offset = f.page.min(count.saturating_sub(1) / 100) * 100;
    Ok((all.into_iter().skip(offset).take(100).collect(), count))
}

pub fn product_filter_options(
    pool: Option<&Pool>,
) -> std::result::Result<(Vec<String>, Vec<String>), String> {
    if let Some(pool) = pool {
        let mut conn = pool.get_conn().map_err(|e| e.to_string())?;
        let category=conn.query("SELECT DISTINCT category FROM products WHERE category IS NOT NULL ORDER BY category").map_err(|e|e.to_string())?;
        let units=conn.query("SELECT DISTINCT COALESCE(NULLIF(purchase_unit,''),base_unit) FROM products ORDER BY 1").map_err(|e|e.to_string())?;
        return Ok((category, units));
    }
    let data = super::demo::products();
    let categories = data
        .iter()
        .map(|p| p.category.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let units = data
        .iter()
        .map(|p| p.purchase_unit.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    Ok((categories, units))
}

pub fn insert_product(pool: &Pool, p: &NewProductInput) -> Result<i32> {
    p.validate()?;
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    let id = insert_product_in_tx(&mut tx, p, None)?;
    tx.commit()?;
    Ok(id)
}

pub fn insert_product_for_operator(pool: &Pool, p: &NewProductInput, operator: i32) -> Result<i32> {
    p.validate()?;
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    if p.initial_stock > 0 { super::operations::lock_stock_operator(&mut tx, operator)?; }
    else { super::operations::lock_operator(&mut tx, operator)?; }
    let id = insert_product_in_tx(&mut tx, p, Some(operator))?;
    tx.commit()?;
    Ok(id)
}

fn insert_product_in_tx(tx: &mut Transaction<'_>, p: &NewProductInput, operator: Option<i32>) -> Result<i32> {
    tx.exec_drop(
        "INSERT INTO products (code, name, category, supplier_id, base_unit, purchase_unit, min_stock, buy_price, is_active) \
         VALUES (:code, :name, :cat, :sup, :unit, :purchase_unit, :min, :buy, 1)",
        params! {
            "code" => &p.code,
            "name" => &p.name,
            "cat" => &p.category,
            "sup" => p.supplier_id,
            "unit" => &p.base_unit,
            "purchase_unit" => &p.purchase_unit,
            "min" => p.min_stock,
            "buy" => p.buy_price,
        },
    )?;

    let prod_id: i32 = tx.last_insert_id().unwrap_or(0) as i32;

    for (u_name, conv, sell_price) in &p.units {
        if !u_name.trim().is_empty() {
            tx.exec_drop(
                "INSERT INTO product_units (product_id, unit_name, conversion_qty, sell_price) \
                 VALUES (:pid, :uname, :conv, :sell)",
                params! {
                    "pid" => prod_id,
                    "uname" => u_name,
                    "conv" => conv,
                    "sell" => sell_price,
                },
            )?;
        }
    }

    if p.initial_stock > 0 {
        let bno = if p.batch_no.trim().is_empty() {
            "B001".to_string()
        } else {
            p.batch_no.clone()
        };
        tx.exec_drop(
            "INSERT INTO product_batches (product_id, batch_no, expired_date, stock, buy_price) \
             VALUES (:pid, :bno, :exp, :stock, :buy)",
            params! {
                "pid" => prod_id,
                "bno" => &bno,
                "exp" => &p.expired_date,
                "stock" => p.initial_stock,
                "buy" => p.buy_price,
            },
        )?;

        let batch_id: i32 = tx.last_insert_id().unwrap_or(0) as i32;

        tx.exec_drop(
            "INSERT INTO stock_cards (product_id, batch_id, ref_type, ref_no, qty_in, qty_out, balance_after,operator_id) \
             VALUES (:pid, :bid, 'OPNAME', 'STOK-AWAL', :qin, 0, :bal,:operator)",
            params! {
                "pid" => prod_id,
                "bid" => batch_id,
                "qin" => p.initial_stock,
                "bal" => p.initial_stock,
                "operator" => operator,
            },
        )?;
    }

    Ok(prod_id)
}

#[cfg(test)]
pub fn import_product_inputs(pool: &Pool, products: &[NewProductInput]) -> Result<()> {
    import_product_inputs_progress(pool, products, |_| {})
}

#[cfg(test)]
pub fn import_product_inputs_progress(
    pool: &Pool,
    products: &[NewProductInput],
    progress: impl FnMut(usize),
) -> Result<()> {
    import_product_inputs_progress_with_operator(pool,products,None,progress)
}

pub fn import_product_inputs_progress_for_operator(pool:&Pool, products:&[NewProductInput], operator:i32, progress:impl FnMut(usize))->Result<()> {
    import_product_inputs_progress_with_operator(pool,products,Some(operator),progress)
}

fn import_product_inputs_progress_with_operator(pool:&Pool,products:&[NewProductInput],operator:Option<i32>,mut progress:impl FnMut(usize))->Result<()> {
    for product in products {
        product.validate()?;
    }
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    if let Some(operator)=operator {
        if products.iter().any(|product|product.initial_stock>0){super::operations::lock_stock_operator(&mut tx,operator)?;}
        else {super::operations::lock_operator(&mut tx,operator)?;}
    }
    for (index, product) in products.iter().enumerate() {
        insert_product_in_tx(&mut tx, product, operator)?;
        progress(index + 1);
    }
    tx.commit()
}

#[cfg(test)]
pub fn update_product(pool: &Pool, id: i32, p: &NewProductInput) -> Result<()> {
    update_product_with_operator(pool,id,p,None)
}

pub fn update_product_for_operator(pool: &Pool, id: i32, p: &NewProductInput, operator: i32) -> Result<()> {
    update_product_with_operator(pool,id,p,Some(operator))
}

fn update_product_with_operator(pool: &Pool, id: i32, p: &NewProductInput, operator: Option<i32>) -> Result<()> {
    p.validate()?;
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    if let Some(operator) = operator { super::operations::lock_operator(&mut tx, operator)?; }
    let unit: Option<String> = tx.exec_first(
        "SELECT base_unit FROM products WHERE id=:id FOR UPDATE",
        params! {"id"=>id},
    )?;
    if unit.as_deref() != Some(p.base_unit.as_str()) {
        return Err(input_error(
            "Satuan dasar obat yang sudah dibuat tidak dapat diubah",
        ));
    }
    tx.exec_drop("UPDATE products SET code=:code,name=:name,category=:category,supplier_id=:sup,purchase_unit=:purchase_unit,min_stock=:min,buy_price=:buy WHERE id=:id",params!{"id"=>id,"code"=>&p.code,"name"=>&p.name,"category"=>&p.category,"sup"=>p.supplier_id,"purchase_unit"=>&p.purchase_unit,"min"=>p.min_stock,"buy"=>p.buy_price})?;
    tx.exec_drop(
        "DELETE FROM product_units WHERE product_id=:id",
        params! {"id"=>id},
    )?;
    for (name, conversion, price) in &p.units {
        tx.exec_drop("INSERT INTO product_units(product_id,unit_name,conversion_qty,sell_price) VALUES(:id,:name,:conv,:price)",params!{"id"=>id,"name"=>name,"conv"=>conversion,"price"=>price})?;
    }
    tx.commit()
}

#[cfg(test)]
pub fn delete_products(pool: &Pool, ids: &[i32]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    if ids.len() > 1000 || ids.iter().any(|id| *id <= 0) {
        return Err(input_error("Pilihan obat tidak valid"));
    }
    let sql = format!(
        "UPDATE products SET is_active=0 WHERE id IN ({})",
        vec!["?"; ids.len()].join(",")
    );
    let params = ids.iter().map(|id| Value::from(*id)).collect::<Vec<_>>();
    pool.get_conn()?.exec_drop(sql, params)
}

pub fn set_product_active(pool: &Pool, ids: &[i32], active: bool, operator: i32) -> Result<()> {
    if ids.is_empty() || ids.len()>1000 || ids.iter().any(|id|*id<=0) {return Err(input_error("Pilih obat yang valid"));}
    let mut conn=pool.get_conn()?;
    let mut tx=conn.start_transaction(TxOpts::default())?;
    super::operations::lock_stock_operator(&mut tx,operator)?;
    let placeholders=vec!["?";ids.len()].join(",");
    let params=ids.iter().map(|id|Value::from(*id)).collect::<Vec<_>>();
    let found:Vec<i32>=tx.exec(format!("SELECT id FROM products WHERE id IN ({placeholders}) ORDER BY id FOR UPDATE"),params.clone())?;
    if found.len()!=ids.iter().collect::<std::collections::BTreeSet<_>>().len(){return Err(input_error("Obat tidak ditemukan"));}
    let mut update_params=vec![Value::from(active)];
    update_params.extend(params);
    tx.exec_drop(format!("UPDATE products SET is_active=? WHERE id IN ({placeholders})"),update_params)?;
    tx.commit()
}

pub fn supplier_choices(pool: &Pool, include_id: Option<i32>) -> Result<Vec<(i32,String,String,String)>> {
    let rows: Vec<(i32,String,Option<String>,Option<String>,bool)>=pool.get_conn()?.exec("SELECT id,name,phone,address,is_active FROM suppliers WHERE is_active=1 OR id=:include ORDER BY is_active DESC,name,id",params!{"include"=>include_id})?;
    Ok(rows.into_iter().map(|(id,name,phone,address,active)|(id,if active{name}else{format!("{name} (nonaktif)")},phone.unwrap_or_default(),address.unwrap_or_default())).collect())
}

pub fn get_all_suppliers(pool: &Pool) -> Result<Vec<(i32,String,String,String)>> {
    let rows:Vec<(i32,String,Option<String>,Option<String>,bool)>=pool.get_conn()?.query("SELECT id,name,phone,address,is_active FROM suppliers ORDER BY is_active DESC,name,id")?;
    Ok(rows.into_iter().map(|(id,name,phone,address,active)|(id,if active{name}else{format!("{name} (nonaktif)")},phone.unwrap_or_default(),address.unwrap_or_default())).collect())
}

pub fn get_purchase_price(pool: &Pool, product: i32, unit: &str) -> Result<Option<f64>> {
    pool.get_conn()?.exec_first("SELECT i.buy_price FROM purchase_items i JOIN product_units u ON u.product_id=i.product_id AND u.unit_name=i.unit_name AND u.conversion_qty=i.conversion_qty WHERE i.product_id=:product AND i.unit_name=:unit ORDER BY i.id DESC LIMIT 1",params!{"product"=>product,"unit"=>unit})
}

// Suppliers
pub fn insert_supplier(pool: &Pool, name: &str, phone: &str, address: &str) -> Result<i32> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO suppliers (code, name, phone, address, is_active) VALUES (CONCAT('SUP-',UUID_SHORT()), :name, :phone, :addr, 1)",
        params! {
            "name" => name,
            "phone" => phone,
            "addr" => address,
        },
    )?;
    Ok(conn.last_insert_id() as i32)
}

// Customers
pub fn get_customers(pool: &Pool) -> Result<Vec<(i32, String, String, String)>> {
    let mut conn = pool.get_conn()?;
    let rows: Vec<(i32, String, Option<String>, Option<String>)> = conn.query(
        "SELECT id, name, phone, address FROM customers WHERE is_active=1 ORDER BY name ASC",
    )?;
    Ok(rows
        .into_iter()
        .map(|(id, name, p, a)| {
            (
                id,
                name,
                p.unwrap_or_else(|| "-".to_string()),
                a.unwrap_or_else(|| "-".to_string()),
            )
        })
        .collect())
}

pub fn insert_customer(pool: &Pool, name: &str, phone: &str, address: &str) -> Result<i32> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO customers (name, phone, address) VALUES (:name, :phone, :addr)",
        params! {
            "name" => name,
            "phone" => phone,
            "addr" => address,
        },
    )?;
    Ok(conn.last_insert_id() as i32)
}

// Doctors
pub fn insert_doctor(pool: &Pool, name: &str, sip_no: &str) -> Result<i32> {
    let mut conn = pool.get_conn()?;
    conn.exec_drop(
        "INSERT INTO doctors (name, sip_no) VALUES (:name, :sip)",
        params! {
            "name" => name,
            "sip" => sip_no,
        },
    )?;
    Ok(conn.last_insert_id() as i32)
}

// Physical counts apply to an explicit batch, never to an arbitrary batch by ID.
#[cfg(test)]
pub fn get_stock_opname_items(
    pool: &Pool,
) -> Result<Vec<(i32, i32, String, String, String, String, String, i32)>> {
    pool.get_conn()?.query("SELECT p.id,b.id,p.code,p.name,p.base_unit,b.batch_no,COALESCE(DATE_FORMAT(b.expired_date,'%Y-%m-%d'),'—'),b.stock FROM products p JOIN product_batches b ON b.product_id=p.id WHERE p.is_active=1 ORDER BY p.name,b.expired_date IS NULL,b.expired_date,b.id")
}

#[cfg(test)]
pub fn get_opname_batches(pool: &Pool, product: i32) -> Result<Vec<ProductBatch>> {
    let rows: Vec<(i32,String,Option<String>,i32,f64)> = pool.get_conn()?.exec("SELECT id,COALESCE(batch_no,''),DATE_FORMAT(expired_date,'%Y-%m-%d'),stock,buy_price FROM product_batches WHERE product_id=:id ORDER BY expired_date IS NULL,expired_date,id",params! {"id"=>product})?;
    Ok(rows
        .into_iter()
        .map(
            |(id, batch_no, expired_date, stock, buy_price)| ProductBatch {
                id,
                product_id: product,
                batch_no,
                expired_date,
                stock,
                buy_price,
            },
        )
        .collect())
}

#[cfg(test)]
pub fn save_batch_stock_opname(
    pool: &Pool,
    product: i32,
    batch: i32,
    expected: i32,
    quantity: i32,
    reason: &str,
    operator: i32,
) -> Result<()> {
    if quantity < 0 || expected < 0 || reason.trim().is_empty() || reason.chars().count() > 50 {
        return Err(input_error(
            "Stok tidak boleh negatif; alasan wajib diisi, maksimum 50 karakter",
        ));
    }
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    super::operations::lock_stock_operator(&mut tx, operator)?;
    let active: Option<i32> = tx.exec_first(
        "SELECT id FROM products WHERE id=:id AND is_active=1 FOR UPDATE",
        params! {"id"=>product},
    )?;
    if active.is_none() {
        return Err(input_error("Obat tidak aktif atau tidak ditemukan"));
    }
    let stock: Option<i32> = tx.exec_first(
        "SELECT stock FROM product_batches WHERE id=:batch AND product_id=:product FOR UPDATE",
        params! {"batch"=>batch,"product"=>product},
    )?;
    let stock = stock.ok_or_else(|| input_error("Batch tidak ditemukan untuk obat ini"))?;
    if stock != expected {
        return Err(input_error(
            "Stok batch berubah saat dihitung. Tutup, muat ulang, lalu hitung kembali.",
        ));
    }
    let difference = quantity as i64 - stock as i64;
    if difference != 0 {
        tx.exec_drop(
            "UPDATE product_batches SET stock=:qty WHERE id=:id",
            params! {"qty"=>quantity,"id"=>batch},
        )?;
        tx.exec_drop("INSERT INTO stock_cards(product_id,batch_id,ref_type,ref_no,qty_in,qty_out,balance_after,operator_id) SELECT :product,:batch,'OPNAME',:reason,:qin,:qout,COALESCE(SUM(stock),0),:op FROM product_batches WHERE product_id=:product",params! {"product"=>product,"batch"=>batch,"reason"=>reason.trim(),"qin"=>difference.max(0),"qout"=>(-difference).max(0),"op"=>operator})?;
    }
    tx.commit()
}

pub fn named_people(
    pool: Option<&Pool>,
    table: &str,
) -> std::result::Result<Vec<(i32, String)>, String> {
    if !matches!(table, "salespeople" | "doctors" | "users") {
        return Err("Jenis data tidak valid".into());
    }
    if let Some(pool) = pool {
        let column = if table == "users" {
            "full_name"
        } else {
            "name"
        };
        return pool
            .get_conn()
            .and_then(|mut c| {
                c.query(format!(
                    "SELECT id,{column} FROM {table} WHERE is_active=1 ORDER BY {column}"
                ))
            })
            .map_err(|e| e.to_string());
    }
    if table == "salespeople" {
        return Ok(vec![(1, "Sales contoh".into())]);
    }
    Ok(super::demo::master_rows(table)
        .into_iter()
        .map(|r| {
            (
                r[0].parse().unwrap_or(0),
                r[if table == "users" { 2 } else { 1 }].clone(),
            )
        })
        .collect())
}

#[cfg(test)]
pub fn import_suppliers(pool: &Pool, rows: &[Vec<String>]) -> Result<()> {
    import_suppliers_with_operator(pool,rows,None)
}

pub fn import_suppliers_for_operator(pool:&Pool,rows:&[Vec<String>],operator:i32)->Result<()> {
    import_suppliers_with_operator(pool,rows,Some(operator))
}

fn import_suppliers_with_operator(pool: &Pool, rows: &[Vec<String>], operator:Option<i32>) -> Result<()> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    if let Some(operator)=operator{super::operations::lock_operator(&mut tx,operator)?;}
    for row in rows {
        if row.len() != 7 || row[1].trim().is_empty() {
            return Err(input_error("Data suplier tidak lengkap"));
        }
        let code = if row[0].is_empty() {
            let id: u64 = tx
                .query_first("SELECT UUID_SHORT()")?
                .ok_or_else(|| input_error("Kode gagal dibuat"))?;
            format!("SUP-{id}")
        } else {
            row[0].clone()
        };
        tx.exec_drop("INSERT INTO suppliers(code,name,phone,address,email,bank_account,notes) VALUES(?,?,?,?,?,?,?)",(&code,&row[1],&row[2],&row[3],&row[4],&row[5],&row[6]))?;
    }
    tx.commit()
}

pub fn get_sale(pool: &Pool, id: i32) -> Result<crate::models::Sale> {
    let mut conn = pool.get_conn()?;
    let row:Row=conn.exec_first("SELECT s.*,DATE_FORMAT(sale_date,'%Y-%m-%d %H:%i:%s') date_text,DATE_FORMAT(due_date,'%Y-%m-%d') due_text FROM sales s WHERE id=?",(id,))?.ok_or_else(||input_error("Faktur tidak ditemukan"))?;
    macro_rules! field {
        ($name:literal) => {
            row.get($name)
                .ok_or_else(|| input_error(concat!("Data faktur tidak lengkap: ", $name)))?
        };
    }
    let items:Vec<(i32,i32,String,String,String,i32,i32,i32,f64,f64,f64)>=conn.exec("SELECT i.id,i.product_id,COALESCE(i.product_code_snapshot,p.code),COALESCE(i.product_name_snapshot,p.name),i.unit_name,i.qty,i.conversion_qty,i.qty_in_base,i.sell_price,i.discount,i.subtotal FROM sale_items i JOIN products p ON p.id=i.product_id WHERE i.sale_id=? ORDER BY i.id",(id,))?;
    Ok(crate::models::Sale {
        id,
        invoice_no: field!("invoice_no"),
        sale_date: field!("date_text"),
        payment_type: field!("payment_type"),
        due_date: row.get("due_text").unwrap_or(None),
        customer_id: row.get("customer_id").unwrap_or(None),
        doctor_id: row.get("doctor_id").unwrap_or(None),
        salesperson_id: row.get("salesperson_id").unwrap_or(None),
        shipping: field!("shipping"),
        operator_id: field!("operator_id"),
        subtotal: field!("subtotal"),
        discount: field!("discount"),
        grand_total: field!("grand_total"),
        paid_amount: field!("paid_amount"),
        change_amount: field!("change_amount"),
        total_profit: field!("total_profit"),
        items: items
            .into_iter()
            .map(
                |(
                    item,
                    product_id,
                    code,
                    name,
                    unit,
                    qty,
                    conversion,
                    base,
                    price,
                    discount,
                    total,
                )| crate::models::SaleItem {
                    id: item,
                    sale_id: id,
                    product_id,
                    product_code: code,
                    product_name: name,
                    unit_name: unit,
                    qty,
                    conversion_qty: conversion,
                    qty_in_base: base,
                    sell_price: price,
                    discount,
                    subtotal: total,
                    batch_allocations: Vec::new(),
                },
            )
            .collect(),
    })
}
