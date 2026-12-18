# Audit dan perbaikan alur selain penjualan

Tanggal: 18 Desember 2026. Dasar pemeriksaan: working tree dari `55439ea`, termasuk perubahan barcode, keyboard, opname, dan kas yang belum di-commit. Audit menelusuri antarmuka FLTK sampai penyimpanan MariaDB. Perbaikan berikut sudah diterapkan; alur penjualan yang sudah diterima tetap menjadi acuan interaksi.

## Perbaikan yang selesai

| Bagian | Masalah sebelum perbaikan | Perilaku sekarang |
| --- | --- | --- |
| Opname | Dua penerimaan dengan obat, batch, dan ED sama tampil sebagai dua hitungan. Mengisi fisik 20 pada satu penerimaan mengubah stok total 20 menjadi 30. | Satu hitungan per lot fisik obat+batch+ED. Lapisan biaya, ID penerimaan, dan referensi retur tetap terpisah. Stok layak jual dan rusak dihitung terpisah. Snapshot seluruh lapisan menolak penyimpanan jika stok atau penerimaan berubah. |
| Obat nonaktif | Stok masih ada tetapi hilang dari master, opname, dan nilai persediaan. Tidak tersedia aktivasi ulang. | Filter Aktif/Nonaktif/Semua dan aktivasi ulang tersedia. Persediaan dan opname tetap menampilkan obat nonaktif; transaksi baru menolaknya. Barcode tetap unik. |
| Master pendukung | Pencarian dilakukan sesudah mengambil 500 data; suplier/pelanggan/Sales nonaktif tidak dapat diaktifkan kembali. | Pencarian SQL sebelum pagination 100 baris. Filter status dan aktivasi ulang tersedia. Ekspor suplier mengambil seluruh hasil pencarian. |
| Suplier | Form pembelian menyimpan daftar lama; edit obat bisa menghapus relasi suplier nonaktif. | Pilihan pembelian dimuat ulang saat tampil/F5 tanpa kehilangan draf atau pilihan ID. Edit obat menyertakan suplier tersimpan yang nonaktif. Pembelian baru menolak suplier nonaktif. Kegagalan pemuatan ditampilkan. |
| Satuan beli | Diketik bebas; draf memakai satuan atau konversi master lama masih dapat disimpan. | Satuan beli dipilih dari satuan master. Penyimpanan memeriksa satuan beli dan konversi terbaru. Satuan transaksi terkunci. Harga awal memakai harga faktur satuan terakhir dengan konversi yang sama, bukan HPP setelah potongan/pajak. |
| Pending pembelian | Koreksi faktur/suplier meninggalkan draf asal. | ID draf tetap dibawa saat dipulihkan, dikoreksi, dipending, dan diselesaikan. Penyelesaian menghapus sumber secara atomik. Sumber terpakai, milik operator lain, dan benturan dengan draf lain ditolak. Perbedaan huruf besar/kecil ASCII memakai identitas yang sama. |
| Review pembelian | Batch/ED tidak terlihat; koreksi item memerlukan hapus/tambah ulang. Tanggal lama terbawa ke faktur berikutnya. | Keranjang menampilkan batch/ED. F8 memilih keranjang, F4/Enter mengoreksi item. F1 pada riwayat membuka pembelian baru. F5 dan penyelesaian mengembalikan tanggal hari ini, jatuh tempo +30 hari, Tunai, serta pilihan awal suplier. |
| Riwayat pembelian | Nama/kode faktur berubah saat master berubah. | Kode/nama disimpan sebagai snapshot saat penerimaan. Migrasi mengisi faktur lama dari master yang tersedia saat pembaruan; nama yang berubah sebelum migrasi tidak dapat dipulihkan otomatis. |
| Hutang/piutang | Tagihan lama hilang karena tanggal bawaan bulan berjalan. | Seluruh tagihan belum lunas tampil secara bawaan. Filter tanggal faktur bersifat pilihan. |
| Laporan | Pencarian sesudah limit; cetak/ekspor hanya berisi hasil awal. | Pencarian sebelum pagination, jumlah hasil cocok, dan urutan stabil. Cetak/ekspor mengambil seluruh hasil cocok. Di atas 100.000 baris, batas perlu dikonfirmasi dan keluaran diberi penanda terpotong. |
| Barcode Excel | Sel numerik berformat `000123` masuk sebagai `123`; validasi jalur tambah/edit/impor berbeda. | Semua jalur memakai validasi barcode yang sama. Sel barcode numerik ditolak dengan nomor baris; sel teks mempertahankan nol depan. Impor diberi label hanya menambah data baru. |
| Hak akses | Kontrol UI dapat memakai peran sesi lama. | Mutasi master, pembelian, pembayaran, opname, retur, dan refund memeriksa akun aktif/peran terkini di database. Pengelolaan karyawan hanya Admin; Admin aktif terakhir dilindungi. Riwayat keuangan untuk Kasir dibatasi penjualan. |

## Retur dan uang refund

Sesuai keputusan pengguna, retur barang dan penyelesaian uang dipisahkan. Refund saat retur boleh nol; saldo refund tersimpan sampai uang benar-benar diterima dari suplier atau dibayar ke pelanggan. Pembayaran berikutnya dicatat pada `return_refunds`. Kas menghitung refund awal dan setiap pembayaran berikutnya sekali pada tanggal sebenarnya. Nominal yang melebihi sisa ditolak.

Retur penjualan memilih Layak jual/Rusak. Barang rusak masuk `quarantine_stock`, bukan stok yang dapat dijual. Retur pembelian memilih sumber stok layak jual atau rusak, dan ditolak bila lapisan penerimaan tidak lagi cukup. Kartu stok mencatat perubahan masing-masing kondisi. Retur dan penyelesaian refund memerlukan Admin aktif.

Menu menjadi **Riwayat pembayaran** dan **Riwayat retur**. Pembayaran hutang/piutang dimulai dari faktur tagihan; retur dimulai dari faktur asal. Riwayat retur menampilkan semua tanggal secara bawaan agar refund lama tetap dapat diselesaikan.

Batas saat ini: retur masih satu faktur utuh. Kondisi berlaku untuk seluruh barang pada retur tersebut. Pembayaran dianggap kas; transfer/kartu dan penutupan shift per karyawan belum dipisahkan. Database LAN bersama tetap bukan layanan dengan autentikasi koneksi per operator. Normalisasi identitas pending mencakup huruf ASCII; kesetaraan aksen/Unicode dari collation MariaDB belum disamakan dalam key Rust.

## Bug tambahan yang ditemukan saat pengujian

- Batch lama dengan `NULL` membuat pembacaan master dan alokasi penjualan gagal. Pembacaan sekarang menyamakan `NULL` dengan nomor batch kosong; opname mengelompokkan keduanya sebagai satu lot tanpa nomor batch.
- SQL pelunasan refund memakai parameter sesudah tanda minus tanpa spasi, sehingga parser parameter MySQL meninggalkan `:amount`. SQL diperbaiki; workflow memverifikasi pembayaran sebagian, pelunasan, kas, dan penolakan kelebihan bayar.
- Data contoh pembelian memakai satuan yang berbeda dari satuan beli master. Fixture sekarang mengikuti satuan master dan mempertahankan jumlah dasar yang sama.
- Backspace/Delete di pemisah ribuan diproses oleh input native sebelum aturan penghapusan digit. Handler nominal sekarang berjalan lebih dahulu, sehingga angka dapat diedit di tengah nilai.
- Layout sidebar menulis status buka/tutup ke nilai tekan tombol native. Resize saat klik pertama membatalkan callback saat tombol dilepas. Status chevron sekarang terpisah dari nilai tekan tombol. Navigasi shell juga diproses sebelum dispatch native agar satu tombol panah hanya memindahkan fokus sekali.
- Seleksi tabel memproses panah native lalu panah custom, sehingga empat Shift+panah memilih sembilan baris. Handler seleksi bersama sekarang berjalan sebelum native; Shift memilih rentang dan Ctrl memilih baris terpisah tanpa pergerakan ganda.

## Verifikasi

- `env -u DISPLAY cargo test --offline`: **29 lulus**, dua workflow database diabaikan pada suite tanpa database.
- `python3 tests/database_workflow.py`: **dua workflow lulus** pada MariaDB sementara di `/tmp`, melalui Unix socket tanpa TCP. Database dan konfigurasi apotek asli tidak digunakan.
- Workflow tambahan memeriksa lot fisik/lapisan biaya, stok rusak, perubahan snapshot, batch NULL, obat nonaktif, satuan/konversi, snapshot faktur, sumber/benturan pending, suplier nonaktif, 601 master, 501 laporan, tagihan lama, peran aktif, refund tertunda, kas, retur rusak, pencarian pelanggan Umum, dan migrasi ulang.
- `python3 tests/barcode_decode.py`: **11 kode, tiga preset, dan enam kombinasi obat berhasil didekode persis**.
- Bukti sebelum perbaikan dipertahankan sebagai reproduksi historis pada [non-sales-audit-evidence.json](non-sales-audit-evidence.json); hasil itu tidak menggambarkan perilaku setelah perbaikan.
- `tests/table_redraw.py` dan `tests/sidebar_layout.py`: **lulus** pada Xvfb terisolasi dengan mode contoh. Pemeriksaan mencakup klik pertama sidebar, buka/tutup kelompok, navigasi halaman, seleksi/scroll tabel, resize, fullscreen/Esc, dan menu akun.
- Probe cetak native pada Xvfb: klik Cetak dan Ctrl+P membuka dialog GTK **Print**; Esc membatalkan, status diperbarui, dan aplikasi tetap berjalan. GTK dipaksa memakai `GDK_BACKEND=x11` dengan `WAYLAND_DISPLAY` dihapus agar dialog memakai layar uji yang sama. Tidak ada pekerjaan printer yang dikirim.
- `tests/pos_workflow.py`: **regression lengkap lulus** pada Xvfb/X11 terisolasi. Mencakup pembelian dan koreksi keyboard, pencarian/periode/pagination laporan, riwayat/detail faktur, scan/keranjang, input nominal, pilihan/rentang/jumlah barcode, pratinjau, dialog printer native dan pembatalannya, struk tersimpan, perpindahan sidebar, akun karyawan, footer, filter kredit, serta grafik. Tidak ada pemeriksaan yang dilewati. Checkout mode contoh tetap tidak menulis data; penyimpanan transaksi diperiksa pada workflow database.
- Probe independen memverifikasi akun karyawan, footer dua baris, struk native/Esc, dua baris kredit tanpa Dokter, serta grafik Omzet/Laba/SVG.
- `cargo build --offline`, kompilasi Python untuk skrip regression, dan `git diff --check`: **lulus**. Windows, scanner/printer fisik, dan dua PC LAN belum diverifikasi.

Perbarui server agar migrasi otomatis selesai, kemudian semua klien LAN sebelum beroperasi. Migrasi menambah stok rusak/kartu stok, snapshot pembelian, `refund_due`, dan `return_refunds`; data refund lama tetap dianggap sudah diselesaikan sesuai perilaku versi sebelumnya.
