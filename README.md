# Aplikasi Desktop POS & Manajemen Apotek (Low-Spec & Low-RAM)

Aplikasi desktop *Point of Sale* (POS) dan manajemen inventori apotek yang dirancang **super ringan, cepat, dan stabil** untuk spesifikasi komputer rendah (Intel Core 2 Duo, RAM 1 GB, HDD, Windows 7 SP1 32-bit hingga Windows 11).

Adaptasi modul demo video, pratinjau tampilan, dan batas pengujian tersedia di [panduan adaptasi desktop](docs/video-reference.md). Buka pratinjau berisi data contoh dengan `cargo run -- --preview`. Untuk menambahkan contoh ke database server, jalankan `cargo run -- --seed-demo` sekali; pengisian dapat diulang tanpa duplikasi.

Hasil pemeriksaan fungsi transaksi, stok, pending/cetak, dan batas produk tersedia pada [audit POS](docs/pos-audit.md). Nama pada sidebar dan login mengikuti **Pengaturan → Nama apotek**.

Perbandingan referensi POS, kekurangan operasional, dan kriteria penggunaan tanpa mouse tersedia pada [audit perbandingan POS](docs/pos-gap-review.md). Audit terbaru untuk master, pembelian, persediaan, hutang/piutang, dan retur tersedia pada [audit alur selain penjualan](docs/non-sales-audit.md).

---

## 1. Arsitektur & Teknologi

* **Bahasa:** Rust 1.75.0 (versi resmi terakhir dengan dukungan penuh Windows 7 SP1).
* **Target Binary:** 32-bit (`i686-pc-windows-msvc` atau `i686-pc-windows-gnu`). 1 binary berjalan di Windows 7 32-bit maupun Windows 64-bit.
* **GUI Framework:** `fltk 1.4` (Bundled, flat modern theme, footprint RAM hanya ~20–35 MB).
* **Database:** MariaDB 10.4 / 10.5 (Tuning low-RAM `~50–70 MB`).
* **Jaringan LAN:** Auto-Discovery 2 PC (Gudang & Kasir) menggunakan UDP Broadcast port `45454` tanpa perlu setting IP manual.
* **Printer Struk:** Direct RAW ESC/POS via Windows Print Spooler (Cepat tanpa lag rendering).

---

## 2. Struktur Proyek

```text
kasir_apotek/
├── Cargo.toml                  # Dependensi dan profil optimasi release (opt-level="z", lto=true)
├── rust-toolchain.toml         # Mengunci Rust ke 1.75.0
├── config/
│   ├── my.ini                  # Konfigurasi MariaDB low-RAM (32MB buffer pool, disabled perf schema)
│   └── install_service.bat     # Script 1-klik pasang service MariaDB di PC Gudang
├── sql/
│   ├── schema.sql              # Skema tabel MariaDB (lengkap dengan FEFO batch & kartu stok)
│   └── seed.sql                # Data awal: user admin/kasir, suplier, dokter, contoh obat
└── src/
    ├── main.rs                 # Entry point, routing mode Server/Client, event loop
    ├── db/                     # Koneksi MySQL pool sinkron & query FEFO transaksi
    ├── gui/                    # GUI FLTK (Theme, Login, Layar Kasir, Master Obat)
    ├── hardware/               # Driver cetak RAW ESC/POS struk thermal 58mm/80mm
    ├── models/                 # Struct data (Product, Batch, Unit, Sale, User)
    ├── network/                # Auto-discovery LAN UDP port 45454 (Server & Client)
    └── services/               # Impor dan ekspor Excel
```

---

## 3. Shortcut Keyboard Layar Kasir (Wajib)

| Shortcut | Fungsi |
|---|---|
| **F1**, daftar penjualan | Buka penjualan baru |
| **F1**, kasir | Buka pemilih obat dari master |
| **F2** | Fokus Bayar dan pilih seluruh nominal lama |
| **Enter**, pada Bayar / **F3** | Simpan penjualan, lalu tanyakan apakah ingin mencetak struk |
| **F4** / **Enter** pada baris keranjang | Ubah jumlah barang terpilih, periksa stok, dan hitung ulang diskon/total |
| **F8** | Fokus keranjang; gunakan panah untuk memilih barang |
| **F5** | Transaksi Baru / Bersihkan Keranjang |
| **F6** | Simpan Transaksi Sementara (Pending) |
| **F7** | Buka Daftar Transaksi Pending |
| **Esc**, kasir | Kembali ke riwayat penjualan; keranjang yang belum disimpan tetap tersedia selama sesi |

Login langsung memfokuskan dan memilih username. Ketik username, tekan **Tab** atau **Enter** ke password, lalu **Enter** atau Enter numpad untuk masuk. Jika login gagal, password dipilih agar dapat langsung diganti. **Esc** tidak menutup aplikasi. Pada popup, Esc membatalkan/menutup popup; pada fullscreen, Esc memulihkan ukuran jendela terlebih dahulu. Aplikasi dapat ditutup melalui kontrol jendela atau Alt+F4.

Untuk input manual, tekan **F1**, ketik nama/barcode lalu **Enter** untuk mencari. Gunakan **panah atas/bawah** memilih obat, **Enter** menuju jumlah, lalu **Enter** menambah ke keranjang. Satuan terkunci mengikuti master: penjualan memakai satuan dasar, pembelian memakai satuan beli. **Tab** langsung berpindah ke harga/diskon. **Esc** menutup pemilih dan mengembalikan fokus ke barcode; scanner tetap langsung menambah obat saat mengirim barcode dan Enter.

Setelah F1, panah atas/bawah juga langsung memilih obat dari kolom pencarian. Jika pencarian belum diubah, Enter langsung menuju jumlah obat yang disorot; tidak perlu mengeklik daftar terlebih dahulu.

Kolom nominal rupiah memakai pemisah ribuan otomatis: ketik `110000` untuk menampilkan `110.000`. Gunakan koma untuk pecahan, misalnya `1.200,50`. Bayar, harga, diskon rupiah, dan ongkos memakai format ini; posisi kursor dan pilihan teks tetap mengikuti pengeditan keyboard.

Setelah **F2**, ketik nominal lalu tekan **Enter** atau **F3**. Transaksi dan pengurangan stok disimpan sebelum pertanyaan **Ya/Tidak** cetak ditampilkan. **Enter** memilih cetak; **Esc** melewati cetak. Pilihan juga dapat dijangkau dengan **Tab** dan dipilih dengan **Space**. Setelah cetak selesai atau memilih Tidak, aplikasi otomatis kembali ke riwayat penjualan dengan fokus di tabel. **F1** membuka penjualan berikutnya. Jika cetak tidak selesai, pesan memberitahukan bahwa faktur tetap tersimpan sebelum kembali ke riwayat. Jika penyimpanan gagal, keranjang tetap terbuka untuk diperbaiki. Pratinjau dan cetak ulang tersedia dari riwayat penjualan memakai faktur tersimpan, tanpa transaksi atau pengurangan stok baru.


**F10** memindahkan fokus antara konten dan sidebar. Dari tabel, **panah kiri** langsung kembali ke sidebar. Di sidebar, **panah atas/bawah** memilih menu yang aktif, **kanan** membuka kelompok atau halaman, dan **Enter** membuka halaman. **Kiri** pada menu anak kembali ke judul kelompok; kiri lagi menutup kelompok. Kanan pada menu halaman yang sedang aktif mengembalikan fokus konten tanpa memuat ulang. Pemilihan baris dan input tetap tersedia. Panah kiri/kanan pada kolom teks tetap mengedit teks; gunakan F10 untuk pindah ke sidebar.

Pada tabel master dan antrean barcode, **panah**, **Home/End**, serta **PageUp/PageDown** memilih baris. **Shift** memilih rentang. **Ctrl+panah** memindahkan fokus tanpa mengubah pilihan; **Ctrl+Space** menambah/membuang baris yang terfokus. **Ctrl+A** memilih semua baris pada halaman. Tombol **Menu** atau **Shift+F10** membuka tindakan obat terfokus; cetak barcode mempertahankan pilihan beberapa obat.

**Barcode kemasan asli** didaftarkan lewat Master obat → Menu/Shift+F10 → Daftarkan barcode kemasan. Scan kemasan atau tempel hasil bacaan HP, tekan Enter menuju tombol Daftarkan, lalu Enter/F3 untuk menyimpan. Pada Tambah/Edit obat, hasil scan juga dapat diisi pada kolom barcode. Kode disimpan sebagai teks utuh, termasuk nol di depan. POS mencocokkan hasil bacaan scanner, sehingga dua pola berbeda yang menghasilkan kode sama tetap menemukan obat yang sama. Kode yang sudah dipakai obat lain ditolak. Tombol Buat barcode hanya digunakan bila kemasan belum punya barcode; pendaftaran barcode asli tidak meminta cetak ulang. Untuk uji tanpa scanner, scan kemasan memakai aplikasi kamera barcode, daftarkan hasilnya, lalu scan kemasan lagi dan tempel hasilnya pada kasir dengan Enter. Cetak label yang tersedia tetap memakai Code 128.

**Master** menyediakan filter Aktif/Nonaktif/Semua dan aktivasi ulang. Obat nonaktif tetap terlihat pada persediaan dan opname, tetapi tidak dipakai untuk transaksi baru. Suplier lama yang nonaktif tetap tersimpan pada obat; pembelian baru wajib memakai suplier aktif. Satuan beli dipilih dari satuan yang sudah dibuat. Impor Excel hanya menambah data baru; barcode wajib berupa sel teks agar nol depan tetap utuh.

**Pembelian**: **F1** pada riwayat membuka pembelian baru; **F1** pada form membuka master obat. Harga awal mengikuti harga satuan faktur terakhir dengan konversi yang sama. Keranjang menampilkan batch dan ED; **F8** fokus keranjang, **F4/Enter** mengoreksi jumlah, harga, diskon, batch, serta ED. Satuan mengikuti master. **F6** menyimpan pending yang sama walaupun faktur/suplier dikoreksi, **F7** membuka pending, dan **F3** menyelesaikan penerimaan sekaligus menghapus draf asal. Draf yang sudah selesai tidak dapat diterima ulang. **F5** memulai faktur baru dengan tanggal hari ini.

**Stok opname** menampilkan satu lot fisik per obat, nomor batch, dan ED, termasuk obat nonaktif, lot habis, dan kedaluwarsa. Penerimaan lot sama dari beberapa faktur dihitung bersama; lapisan biaya dan referensi penerimaan tetap tersimpan. **Enter** membuka hitungan lot terpilih, **F3** menyimpan, **Esc** membatalkan, dan **F5** memuat ulang. Isi stok layak jual dan stok rusak secara terpisah. Admin/Gudang dapat mencatat opname; Kasir ditolak pada halaman, menu obat, dan fungsi database. Alasan dan operator muncul pada kartu stok. Bila penerimaan atau stok berubah selama penghitungan, muat ulang dan hitung kembali.

**Hutang/Piutang** menampilkan seluruh tagihan belum lunas secara bawaan; matikan Semua tanggal untuk membatasi tanggal faktur. Pencarian dilakukan sebelum pagination. Cetak/ekspor mengambil seluruh hasil yang cocok; hasil di atas 100.000 baris memerlukan konfirmasi batas dan diberi penanda terpotong. Rincian faktur pembelian menyimpan kode/nama obat saat penerimaan. Migrasi faktur lama memakai identitas master yang tersedia saat pembaruan.

**Retur** dilakukan dari faktur asal, masih untuk satu faktur utuh. Pilih Layak jual/Rusak untuk retur pelanggan; stok rusak tidak tersedia untuk penjualan. Refund saat retur boleh nol. Catat penyelesaian berikutnya lewat **Riwayat retur** saat uang benar-benar diterima dari suplier atau dibayar ke pelanggan. Kas mengikuti tanggal pembayaran sebenarnya, dan refund tidak dihitung dua kali. Retur dan penyelesaian refund memerlukan Admin aktif.

Menu **Transaksi → Rekap kas** menampilkan saldo awal, penjualan, cicilan piutang, pembelian, pembayaran hutang, refund, kas masuk/keluar manual, kas fisik, serta selisih. **F2** mencatat kas masuk, **F4** kas keluar, **F3** menyimpan hitungan, dan **F5** memuat ulang. Kolom nominal memakai format accounting. Admin/Kasir dapat mencatat kas; Gudang membaca rekap. Rekap berlaku untuk seluruh apotek per tanggal, tanpa langkah buka kasir wajib. Saldo awal diisi per hari; saldo kemarin tidak dibawa otomatis. Semua pembayaran dianggap kas karena metode transfer/kartu belum dipisahkan. Transaksi setelah hitungan membuat hitungan perlu diperbarui.

Versi ini menambah operator kartu stok, rekap kas, stok rusak, snapshot identitas pembelian, saldo refund retur, dan ledger `return_refunds`. Perbarui server dahulu agar migrasi otomatis berjalan, lalu perbarui semua klien LAN sebelum beroperasi. Kartu stok lama tanpa operator tetap terbaca dengan kolom operator kosong. Verifikasi pengembangan memakai database sementara, bukan database apotek asli.

---

## 4. Cara Setup & Kompilasi

### A. Persiapan Toolchain Rust 1.75.0
```bash
# Install Rust 1.75.0
rustup install 1.75.0
rustup default 1.75.0

# Tambahkan target 32-bit Windows
rustup target add i686-pc-windows-msvc
# atau untuk MinGW:
rustup target add i686-pc-windows-gnu
```

### B. Kompilasi Release Binary (Ukuran Minimal)
```bash
cargo build --release --target i686-pc-windows-msvc
```
Hasil file executable berada di `target/i686-pc-windows-msvc/release/kasir_apotek.exe`.

---

## 5. Panduan Instalasi di Apotek (2 Komputer)

### Komputer 1: PC Gudang (Bertindak sebagai Server Database)
1. Ekstrak folder MariaDB Portable 32-bit (versi 10.4 atau 10.5) ke `C:\Apotek\mariadb`.
2. Salin file `config/my.ini` ke `C:\Apotek\config\my.ini`.
3. Klik kanan `config/install_service.bat` -> **Run as Administrator**.
4. Import database:
   ```cmd
   mariadb -u root -p < sql/schema.sql
   mariadb -u root -p < sql/seed.sql
   ```
5. Jalankan aplikasi POS dalam **Mode Server**:
   ```cmd
   kasir_apotek.exe --server
   ```
   *(Aplikasi akan otomatis mengaktifkan UDP listener responder di background port 45454).*

### Komputer 2: PC Kasir (Client)
1. Sambungkan PC Kasir dan PC Gudang ke Switch / Router LAN yang sama.
2. Cukup salin `kasir_apotek.exe` ke Desktop PC Kasir. **TIDAK PERLU install MariaDB.**
3. Buka `kasir_apotek.exe`.
   * Aplikasi akan otomatis mem-broadcast dan mendeteksi IP PC Gudang dalam 1–2 detik.
   * Kasir siap digunakan dengan akun default:
     * **Username:** `kasir`
     * **Password:** `kasir123`
     *(atau akun `admin` / `admin123`)*.
