use super::{operations::lock_stock_operator, queries::input_error};
use mysql::{params, prelude::*, Pool, Transaction, TxOpts};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockLayer {
    pub id: i32,
    pub stock: i32,
    pub quarantine: i32,
}

#[derive(Clone, Debug)]
pub struct StockLot {
    pub id: i32,
    pub product_id: i32,
    pub code: String,
    pub name: String,
    pub unit: String,
    pub batch: String,
    pub expiry: Option<String>,
    pub stock: i64,
    pub quarantine: i64,
    pub layers: Vec<StockLayer>,
}

fn layers(
    tx: &mut Transaction<'_>,
    product: i32,
    batch: &str,
    expiry: &Option<String>,
    lock: bool,
) -> mysql::Result<Vec<StockLayer>> {
    let query = format!("SELECT id,stock,quarantine_stock FROM product_batches WHERE product_id=:product AND COALESCE(batch_no,'')=:batch AND expired_date <=> :expiry ORDER BY id{}", if lock { " FOR UPDATE" } else { "" });
    let rows: Vec<(i32, i32, i32)> = tx.exec(
        query,
        params! {"product"=>product,"batch"=>batch,"expiry"=>expiry},
    )?;
    Ok(rows
        .into_iter()
        .map(|(id, stock, quarantine)| StockLayer {
            id,
            stock,
            quarantine,
        })
        .collect())
}

// Receipt layers retain their own cost and return allocations. A count addresses the
// physical lot, using the database's batch collation and null-safe expiry equality.
pub fn lots(pool: &Pool, product: Option<i32>) -> mysql::Result<Vec<StockLot>> {
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    let rows: Vec<(i32, i32, String, String, String, String, Option<String>)> = tx.exec(
        "SELECT MIN(b.id),p.id,p.code,IF(p.is_active=1,p.name,CONCAT(p.name,' (nonaktif)')),p.base_unit,MIN(COALESCE(b.batch_no,'')),DATE_FORMAT(b.expired_date,'%Y-%m-%d') FROM products p JOIN product_batches b ON b.product_id=p.id WHERE (:product=0 OR p.id=:product) GROUP BY p.id,p.code,p.name,p.is_active,p.base_unit,COALESCE(b.batch_no,''),b.expired_date ORDER BY p.name,b.expired_date IS NULL,b.expired_date,MIN(b.id)",
        params! {"product"=>product.unwrap_or(0)},
    )?;
    let mut result = Vec::with_capacity(rows.len());
    for (id, product_id, code, name, unit, batch, expiry) in rows {
        let layers = layers(&mut tx, product_id, &batch, &expiry, false)?;
        let stock = layers.iter().map(|layer| i64::from(layer.stock)).sum();
        let quarantine = layers.iter().map(|layer| i64::from(layer.quarantine)).sum();
        result.push(StockLot {
            id,
            product_id,
            code,
            name,
            unit,
            batch,
            expiry,
            stock,
            quarantine,
            layers,
        });
    }
    tx.commit()?;
    Ok(result)
}

fn allocate(current: &[i32], target: i32) -> Result<Vec<i32>, String> {
    if target < 0 || current.is_empty() || current.iter().any(|quantity| *quantity < 0) {
        return Err("Jumlah stok dan lapisan penerimaan harus valid".into());
    }
    let mut result = current.to_vec();
    let total: i64 = current.iter().map(|quantity| i64::from(*quantity)).sum();
    let difference = i64::from(target) - total;
    if difference < 0 {
        let mut remaining = -difference;
        for quantity in &mut result {
            let take = remaining.min(i64::from(*quantity));
            *quantity -= take as i32;
            remaining -= take;
        }
    } else {
        let mut remaining = difference;
        for quantity in result.iter_mut().rev() {
            let add = remaining.min(i64::from(i32::MAX - *quantity));
            *quantity += add as i32;
            remaining -= add;
        }
        if remaining != 0 {
            return Err("Stok melewati batas yang didukung".into());
        }
    }
    Ok(result)
}

pub fn save_opname(
    pool: &Pool,
    lot: &StockLot,
    stock: i32,
    quarantine: i32,
    reason: &str,
    operator: i32,
) -> mysql::Result<()> {
    if stock < 0 || quarantine < 0 || reason.trim().is_empty() || reason.chars().count() > 50 {
        return Err(input_error(
            "Stok tidak boleh negatif; alasan wajib diisi, maksimum 50 karakter",
        ));
    }
    let mut conn = pool.get_conn()?;
    let mut tx = conn.start_transaction(TxOpts::default())?;
    lock_stock_operator(&mut tx, operator)?;
    let product: Option<i32> = tx.exec_first(
        "SELECT id FROM products WHERE id=:product FOR UPDATE",
        params! {"product"=>lot.product_id},
    )?;
    if product.is_none() {
        return Err(input_error("Obat tidak ditemukan"));
    }
    let current = layers(&mut tx, lot.product_id, &lot.batch, &lot.expiry, true)?;
    let mut expected = lot.layers.clone();
    expected.sort_by_key(|layer| layer.id);
    if current.is_empty() || current != expected || current.first().map(|layer| layer.id) != Some(lot.id) {
        return Err(input_error("Stok atau penerimaan batch berubah saat dihitung. Tutup, muat ulang, lalu hitung kembali."));
    }
    let normal = allocate(
        &current.iter().map(|layer| layer.stock).collect::<Vec<_>>(),
        stock,
    )
    .map_err(|e| input_error(&e))?;
    let damaged = allocate(
        &current
            .iter()
            .map(|layer| layer.quarantine)
            .collect::<Vec<_>>(),
        quarantine,
    )
    .map_err(|e| input_error(&e))?;
    let before_stock: i64 = current.iter().map(|layer| i64::from(layer.stock)).sum();
    let before_quarantine: i64 = current
        .iter()
        .map(|layer| i64::from(layer.quarantine))
        .sum();
    for ((layer, normal), damaged) in current.iter().zip(normal).zip(damaged) {
        if layer.stock != normal || layer.quarantine != damaged {
            tx.exec_drop(
                "UPDATE product_batches SET stock=:stock,quarantine_stock=:quarantine WHERE id=:id",
                params! {"id"=>layer.id,"stock"=>normal,"quarantine"=>damaged},
            )?;
        }
    }
    let normal_difference = i64::from(stock) - before_stock;
    let quarantine_difference = i64::from(quarantine) - before_quarantine;
    if normal_difference != 0 || quarantine_difference != 0 {
        tx.exec_drop("INSERT INTO stock_cards(product_id,batch_id,ref_type,ref_no,qty_in,qty_out,quarantine_in,quarantine_out,balance_after,operator_id) SELECT :product,:batch,'OPNAME',:reason,:qin,:qout,:kin,:kout,COALESCE(SUM(stock),0),:op FROM product_batches WHERE product_id=:product", params! {"product"=>lot.product_id,"batch"=>lot.id,"reason"=>reason.trim(),"qin"=>normal_difference.max(0),"qout"=>(-normal_difference).max(0),"kin"=>quarantine_difference.max(0),"kout"=>(-quarantine_difference).max(0),"op"=>operator})?;
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::allocate;

    #[test]
    fn physical_count_preserves_receipts_and_allocates_oldest_out_newest_in() {
        assert_eq!(allocate(&[10, 10], 20).unwrap(), [10, 10]);
        assert_eq!(allocate(&[10, 10], 12).unwrap(), [2, 10]);
        assert_eq!(allocate(&[10, 10], 25).unwrap(), [10, 15]);
        assert_eq!(allocate(&[10, 10], 0).unwrap(), [0, 0]);
        assert_eq!(
            allocate(&[i32::MAX, i32::MAX], i32::MAX).unwrap(),
            [0, i32::MAX]
        );
        assert_eq!(
            allocate(&[0, i32::MAX - 1], i32::MAX).unwrap(),
            [0, i32::MAX]
        );
        assert!(allocate(&[], 0).is_err());
        assert!(allocate(&[-1], 0).is_err());
        assert!(allocate(&[1], -1).is_err());
    }
}
