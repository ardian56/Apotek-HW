use super::{
    operations::{date, lock_operator, money},
    queries::input_error,
};
use mysql::{params, prelude::*, Pool, Transaction, TxOpts};

#[derive(Clone, Default)]
pub struct CashRecap {
    pub day: String,
    pub opening: f64,
    pub revision: u64,
    pub actual: Option<f64>,
    pub expected_at_count: Option<f64>,
    pub counted_revision: Option<u64>,
    pub counted_at: Option<String>,
    pub counted_by: String,
    pub totals: Vec<(String, f64)>,
    pub movements: Vec<Vec<String>>,
}

impl CashRecap {
    pub fn expected(&self) -> f64 {
        ((self.opening + self.totals.iter().map(|(_, v)| v).sum::<f64>()) * 100.0).round() / 100.0
    }
    pub fn count_is_current(&self) -> bool {
        self.actual.is_some() && self.counted_revision == Some(self.revision)
    }
}

pub(crate) fn database_day(tx: &mut Transaction<'_>) -> mysql::Result<String> {
    tx.query_first("SELECT DATE_FORMAT(CURRENT_DATE,'%Y-%m-%d')")?
        .ok_or_else(|| input_error("Tanggal server tidak tersedia"))
}

fn lock_day(tx: &mut Transaction<'_>, day: &str) -> mysql::Result<u64> {
    tx.exec_drop(
        "INSERT INTO cash_days(day) VALUES(:day) ON DUPLICATE KEY UPDATE day=VALUES(day)",
        params! {"day"=>day},
    )?;
    tx.exec_first(
        "SELECT revision FROM cash_days WHERE day=:day FOR UPDATE",
        params! {"day"=>day},
    )?
    .ok_or_else(|| input_error("Rekap kas tidak ditemukan"))
}

// ponytail: one lock per pharmacy/day; split by cash drawer if write throughput requires it.
// Lock the day before operator/invoice/stock locks, so a count cannot race a cash transaction.
pub(crate) fn touch_day(tx: &mut Transaction<'_>, day: &str) -> mysql::Result<()> {
    lock_day(tx, day)?;
    tx.exec_drop(
        "UPDATE cash_days SET revision=revision+1 WHERE day=:day",
        params! {"day"=>day},
    )
}

fn lock_cash_operator(tx: &mut Transaction<'_>, operator: i32) -> mysql::Result<()> {
    if !matches!(
        lock_operator(tx, operator)?.to_uppercase().as_str(),
        "ADMIN" | "KASIR"
    ) {
        return Err(input_error("Pencatatan kas hanya untuk Admin atau Kasir"));
    }
    Ok(())
}

fn read_recap(tx: &mut Transaction<'_>, day: &str) -> mysql::Result<CashRecap> {
    let (opening, revision, actual, expected_at_count, counted_revision, counted_at, counted_by):
        (f64, u64, Option<f64>, Option<f64>, Option<u64>, Option<String>, String) = tx.exec_first(
        "SELECT d.opening,d.revision,d.actual,d.expected_at_count,d.counted_revision,DATE_FORMAT(d.counted_at,'%Y-%m-%d %H:%i:%s'),COALESCE(u.full_name,'') FROM cash_days d LEFT JOIN users u ON u.id=d.counted_by WHERE d.day=:day",
        params! {"day"=>day})?.ok_or_else(||input_error("Rekap kas tidak ditemukan"))?;
    // Headers include later installments. Subtract ALL installments to recover the initial cash.
    let totals = tx.exec(
        "SELECT 'Penjualan awal',COALESCE(SUM(s.paid_amount-s.change_amount-COALESCE((SELECT SUM(p.amount) FROM payments p WHERE p.ref_type='PENJUALAN' AND p.ref_id=s.id),0)),0) FROM sales s WHERE s.sale_date>=:day AND s.sale_date<DATE_ADD(:day,INTERVAL 1 DAY)
        UNION ALL SELECT 'Pembayaran piutang',COALESCE(SUM(amount),0) FROM payments WHERE ref_type='PENJUALAN' AND created_at>=:day AND created_at<DATE_ADD(:day,INTERVAL 1 DAY)
        UNION ALL SELECT 'Refund retur pembelian',COALESCE(SUM(refund_amount),0) FROM returns WHERE ref_type='PEMBELIAN' AND created_at>=:day AND created_at<DATE_ADD(:day,INTERVAL 1 DAY)
        UNION ALL SELECT 'Penerimaan refund suplier',COALESCE(SUM(f.amount),0) FROM return_refunds f JOIN returns r ON r.id=f.return_id WHERE r.ref_type='PEMBELIAN' AND f.created_at>=:day AND f.created_at<DATE_ADD(:day,INTERVAL 1 DAY)
        UNION ALL SELECT 'Kas masuk manual',COALESCE(SUM(amount),0) FROM cash_movements WHERE day=:day AND direction='IN'
        UNION ALL SELECT 'Pembelian awal',-COALESCE(SUM(s.paid_amount-COALESCE((SELECT SUM(p.amount) FROM payments p WHERE p.ref_type='PEMBELIAN' AND p.ref_id=s.id),0)),0) FROM purchases s WHERE s.purchase_date=:day
        UNION ALL SELECT 'Pembayaran hutang',-COALESCE(SUM(amount),0) FROM payments WHERE ref_type='PEMBELIAN' AND created_at>=:day AND created_at<DATE_ADD(:day,INTERVAL 1 DAY)
        UNION ALL SELECT 'Refund retur penjualan',-COALESCE(SUM(refund_amount),0) FROM returns WHERE ref_type='PENJUALAN' AND created_at>=:day AND created_at<DATE_ADD(:day,INTERVAL 1 DAY)
        UNION ALL SELECT 'Pembayaran refund pelanggan',-COALESCE(SUM(f.amount),0) FROM return_refunds f JOIN returns r ON r.id=f.return_id WHERE r.ref_type='PENJUALAN' AND f.created_at>=:day AND f.created_at<DATE_ADD(:day,INTERVAL 1 DAY)
        UNION ALL SELECT 'Kas keluar manual',-COALESCE(SUM(amount),0) FROM cash_movements WHERE day=:day AND direction='OUT'", params! {"day"=>day})?;
    let rows: Vec<(String, String, f64, String, String)> = tx.exec(
        "SELECT DATE_FORMAT(m.created_at,'%H:%i:%s'),IF(m.direction='IN','Masuk','Keluar'),m.amount,m.reason,u.full_name FROM cash_movements m JOIN users u ON u.id=m.operator_id WHERE m.day=:day ORDER BY m.id DESC", params! {"day"=>day})?;
    Ok(CashRecap {
        day: day.into(),
        opening,
        revision,
        actual,
        expected_at_count,
        counted_revision,
        counted_at,
        counted_by,
        totals,
        movements: rows
            .into_iter()
            .map(|(time, kind, amount, reason, operator)| {
                vec![time, kind, amount.to_string(), reason, operator]
            })
            .collect(),
    })
}

pub fn recap(pool: &Pool, day: &str) -> Result<CashRecap, String> {
    let day = date(day)?;
    (|| -> mysql::Result<CashRecap> {
        let mut conn = pool.get_conn()?;
        let mut tx = conn.start_transaction(TxOpts::default())?;
        lock_day(&mut tx, &day)?;
        let recap = read_recap(&mut tx, &day)?;
        tx.commit()?;
        Ok(recap)
    })()
    .map_err(|e| e.to_string())
}

pub fn set_opening(
    pool: &Pool,
    day: &str,
    opening: f64,
    revision: u64,
    operator: i32,
) -> Result<(), String> {
    let day = date(day)?;
    let opening = money(&opening.to_string())?;
    (|| -> mysql::Result<()> {
        let mut conn = pool.get_conn()?;
        let mut tx = conn.start_transaction(TxOpts::default())?;
        if lock_day(&mut tx, &day)? != revision {
            return Err(input_error(
                "Rekap kas berubah. Muat ulang sebelum menyimpan saldo awal.",
            ));
        }
        lock_cash_operator(&mut tx, operator)?;
        tx.exec_drop(
            "UPDATE cash_days SET opening=:opening,opening_by=:op,opening_at=NOW(),revision=revision+1 WHERE day=:day",
            params! {"day"=>&day,"opening"=>opening,"op"=>operator},
        )?;
        tx.commit()
    })()
    .map_err(|e| e.to_string())
}

pub fn add_movement(
    pool: &Pool,
    day: &str,
    incoming: bool,
    amount: f64,
    reason: &str,
    operator: i32,
) -> Result<(), String> {
    let day = date(day)?;
    let amount = money(&amount.to_string())?;
    if amount == 0.0 || reason.trim().is_empty() || reason.chars().count() > 250 {
        return Err(
            "Nominal harus lebih dari nol; alasan wajib diisi, maksimum 250 karakter".into(),
        );
    }
    (|| -> mysql::Result<()> {
        let mut conn = pool.get_conn()?;
        let mut tx = conn.start_transaction(TxOpts::default())?;
        touch_day(&mut tx, &day)?;
        lock_cash_operator(&mut tx, operator)?;
        tx.exec_drop("INSERT INTO cash_movements(day,direction,amount,reason,operator_id) VALUES(:day,:direction,:amount,:reason,:op)",
            params! {"day"=>&day,"direction"=>if incoming {"IN"} else {"OUT"},"amount"=>amount,"reason"=>reason.trim(),"op"=>operator})?;
        tx.commit()
    })().map_err(|e|e.to_string())
}

pub fn save_count(
    pool: &Pool,
    snapshot: &CashRecap,
    actual: f64,
    operator: i32,
) -> Result<(), String> {
    let day = date(&snapshot.day)?;
    let actual = money(&actual.to_string())?;
    (|| -> mysql::Result<()> {
        let mut conn = pool.get_conn()?;
        let mut tx = conn.start_transaction(TxOpts::default())?;
        lock_day(&mut tx, &day)?;
        lock_cash_operator(&mut tx, operator)?;
        let current = read_recap(&mut tx, &day)?;
        if current.revision != snapshot.revision || (current.expected()-snapshot.expected()).abs() > 0.001 {
            return Err(input_error("Kas berubah saat dihitung. Muat ulang, lalu hitung kembali."));
        }
        tx.exec_drop("UPDATE cash_days SET actual=:actual,expected_at_count=:expected,counted_revision=revision,counted_at=NOW(),counted_by=:op WHERE day=:day", params! {"day"=>day,"actual"=>actual,"expected"=>current.expected(),"op"=>operator})?;
        tx.commit()
    })().map_err(|e|e.to_string())
}
