# AutoOff

Matikan PC (atau sleep, hibernate, restart, kunci layar) otomatis setelah download selesai, **dari aplikasi apa pun**: Steam, launcher game, browser, torrent, dan lainnya.

*Shuts down your Windows PC when downloads finish, whatever the source. Written in Rust.*

## Cara kerja

AutoOff memantau kecepatan download seluruh jaringan PC. Setelah ada unduhan yang berjalan, lalu kecepatannya turun di bawah batas selama beberapa menit, download dianggap selesai. Setelah itu ada hitung mundur yang bisa dibatalkan, lalu aksi yang kamu pilih dijalankan.

- Tema gelap, kecepatan live dan grafik 2 menit terakhir
- Aksi: Matikan, Sleep, Hibernate, Restart, Kunci
- Pengaturan batas kecepatan, lama tunggu sepi, hitung mundur, dan force shutdown
- Berjalan di system tray; memori sekitar 13-17 MB saat disembunyikan
- Mencegah PC sleep selama memantau
- Pengaturan tersimpan di `%APPDATA%\AutoOff\settings.txt`

## Batasan

AutoOff hanya melihat lalu lintas jaringan, jadi tidak bisa membedakan "selesai" dari "internet putus" atau "di-pause". Dalam kedua kasus itu PC tetap akan dimatikan. Atur lama tunggu sepi sesuai kebutuhan, dan simpan pekerjaanmu sebelum memulai. Opsi force shutdown menutup semua aplikasi tanpa konfirmasi.

## Build

Butuh Windows, [Rust](https://rustup.rs) (toolchain MSVC), dan Visual Studio Build Tools dengan komponen C++ dan Windows SDK.

```powershell
cargo build --release
```

Hasilnya ada di `target\release\autooff.exe`.

Ikon digambar lewat kode di `src/icon.rs`. Untuk membuat ulang `assets/autooff.ico`:

```powershell
cargo run --release --example genicon
```

## Lisensi

MIT, lihat [LICENSE](LICENSE).
