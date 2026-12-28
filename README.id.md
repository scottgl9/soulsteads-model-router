# Soulsteads Model Router

🌐 [English](README.md) · [简体中文](README.zh-CN.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [日本語](README.ja.md) · [Deutsch](README.de.md) · [Bahasa Indonesia](README.id.md) · [Русский](README.ru.md) · [Français](README.fr.md)

README berbahasa Inggris adalah acuan kanonis; jika ada perbedaan, lihat versi aslinya. Terjemahan ini tidak berarti antarmuka produk telah dilokalkan.

<!-- English source: README.md at cacafd2832f7e3f8dcfc28d0d3183d1b639a7b41 (blob 293742802eb097ae91df6a2386b7aedc69194aa7). -->

![Model Router — Satu endpoint untuk model-model Anda.](assets/masthead.svg)

**[Pengaturan](docs/SETUP.md) · [Perutean](docs/ROUTING.md) · [Semua panduan](docs/README.md)**

<p>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache%202.0-blue" alt="License: Apache 2.0" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml"><img src="https://github.com/soulsteads/soulsteads-model-router/actions/workflows/rust.yml/badge.svg?branch=main" alt="GitHub Actions checks" /></a>
  <a href="https://github.com/soulsteads/soulsteads-model-router/releases/latest"><img src="https://img.shields.io/github/v/release/soulsteads/soulsteads-model-router" alt="Latest GitHub release" /></a>
  <img src="https://img.shields.io/badge/rust-2024-informational?logo=rust" alt="Rust 2024" />
  <img src="https://img.shields.io/badge/status-early%20release-yellow" alt="Status: early release" />
</p>

**Satu alamat untuk semua model kompatibel Anda.**

Model Router memberi klien kompatibel OpenAI endpoint yang stabil dan nama model yang dapat digunakan bersama oleh tim Anda. Pindahkan model ke server baru tanpa mengatur ulang setiap aplikasi; rutekan permintaan ke backend terkonfigurasi berdasarkan kemampuan dan kapasitas yang tersedia. Operator dapat mengelola akses dan memeriksa ke mana permintaan dikirim. Router meneruskan permintaan, bukan menjalankan model.

**[Instal Model Router](#install-model-router) · [Lihat editor perutean](#see-your-routing-policy-before-applying-it)**

<a name="see-your-routing-policy-before-applying-it"></a>

## Lihat kebijakan perutean sebelum menerapkannya

Editor visual pada kode sumber saat ini (tidak disertakan dalam paket v0.4.0 yang telah dipublikasikan) memungkinkan Anda melihat permintaan mana menuju model mana, mengurutkan ulang aturan, mengubah tujuan, dan melihat pratinjau urutan pemilihan. Validasi draf sebelum mengekspornya; validasi tidak mengubah Router yang sedang berjalan.

![Editor perutean visual yang menampilkan aturan terurut, model tujuan, dan model keputusan lokal](docs/images/routing-editor.png)

*Dasbor Router yang sebenarnya dari kode sumber saat ini (`3924f68`), menggunakan alias contoh sekali pakai. Editor visual tidak disertakan dalam paket v0.4.0 yang telah dipublikasikan.* [Lihat pratinjau alur perutean](docs/images/routing-flow.png) · [Panduan perutean](docs/ROUTING.md)

<a name="what-you-can-do"></a>

## Yang dapat Anda lakukan

- **Permudah pengaturan klien.** Berikan satu endpoint kepada aplikasi kompatibel OpenAI dan batasi setiap kunci klien hanya pada nama model yang dibutuhkan.
- **Manfaatkan server dengan lebih baik.** Dalam mode terkelola (managed mode), rutekan permintaan ke backend yang memenuhi syarat berdasarkan kemampuan yang dideklarasikan dan kapasitas tersedia.
- **Lihat ke mana permintaan pergi.** Periksa kesehatan backend, kapasitas, dan waktu permintaan di konsol operator.

<a name="model-router-and-gateway-have-different-jobs"></a>

Router meneruskan permintaan ke server model yang sudah Anda jalankan. Ia tidak mengunduh atau menjalankan model; kompatibilitas bergantung pada backend dan permintaan Anda. [Agent Gateway](https://github.com/soulsteads/soulsteads-agent-gateway) memiliki tugas berbeda: mengontrol akses ke tindakan layanan eksternal.

<a name="where-it-helps"></a>

## Kapan ini membantu

- **Pindahkan model tanpa harus mencari setiap aplikasi.** Aplikasi obrolan dan asisten pemrograman Anda sama-sama menggunakan `team-chat`. Saat memindahkan model itu ke mesin yang lebih besar, perbarui rute alih-alih mengubah pengaturan setiap aplikasi.
- **Bagikan dua mesin tanpa menganggap keduanya identik.** Misalnya, satu server menangani teks dan server lain juga bisa membaca gambar. Dengan backend kompatibel yang sudah dikonfigurasi, permintaan berisi tangkapan layar dapat menuju server yang menerima gambar, bukan gagal di server khusus teks. Jika lebih dari satu server memenuhi syarat, Router dapat mempertimbangkan kapasitas yang tersedia.
- **Cari tahu mengapa obrolan tim terasa lambat.** Buka konsol operator untuk memeriksa apakah backend tidak sehat atau slot permintaannya penuh. Ini memberikan titik awal sebelum Anda mengubah klien atau menebak-nebak pengaturan model.

<a name="one-address-doesnt-mean-one-policy"></a>

## Satu alamat tidak berarti satu kebijakan

Endpoint bersama tetap dapat memberikan akses berbeda kepada aplikasi berbeda. Misalnya, beri klien obrolan umum akses hanya ke model harian, dan beri klien pemrograman akses ke model pemrograman yang terpisah. Jika ingin menguji aturan perutean sebelum menggunakannya, [mode bayangan (shadow mode)](docs/ROUTING.md#shadow-mode) mencatat apa yang akan dipilih aturan tersebut tanpa mengirim permintaan ke alternatif itu.

<a name="supported-routes"></a>

## Rute yang didukung

- **LLM multimodal:** rutekan masukan teks dan gambar ke model visi yang kompatibel melalui Chat Completions (`/v1/chat/completions`).
- **Embedding:** rutekan permintaan embedding ke alias model khusus melalui `/v1/embeddings`.
- **Ucapan ke teks (STT):** transkripsikan audio melalui `/v1/audio/transcriptions`.
- **Teks ke ucapan (TTS):** hasilkan audio ucapan melalui `/v1/audio/speech`.
- **Model keputusan:** gunakan model terkonfigurasi untuk memilih di antara tujuan perutean yang diizinkan ketika tidak ada aturan yang cocok.

Lihat [panduan kompatibilitas](docs/COMPATIBILITY.md), [panduan API audio](docs/AUDIO-API.md), dan [panduan perutean](docs/ROUTING.md) untuk pengaturan dan batasannya.

*Bagian dari [infrastruktur tim agen Soulsteads](https://github.com/soulsteads/soulsteads). Gunakan secara mandiri dengan aplikasi yang kompatibel.*

<a name="before-you-start"></a>

## Sebelum mulai

Paket yang telah dipublikasikan membutuhkan server model yang sudah ada untuk mengonfigurasi rute. Build kode sumber saat ini dapat memulai Router kosong dan menghubungkan server model kemudian. Gunakan jaringan tepercaya atau loopback; jangan ekspos Router langsung ke internet.

<a name="try-it"></a>

<a name="install-model-router"></a>

## Instal Model Router

```bash
curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-model-router/main/install.sh | bash
```

Ini menginstal **CLI stabil terbaru yang telah dipublikasikan** (saat ini v0.4.0), tanpa checkout repositori atau Rust; tidak memulai layanan. Jika sudah mempunyai server model, ikuti [panduan mulai cepat versi rilis](docs/SETUP.md#quickstart-with-a-release-binary) untuk mengonfigurasi rute nyata pertama. [Homebrew dan paket lain](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md) juga tersedia.

[Pilih versi atau bangun dari kode sumber](docs/SETUP.md#choose-an-installation-version).

<a name="ask-your-agent"></a><a name="set-it-up-yourself"></a>

**Belum punya server model?** Onboarding dengan konfigurasi awal kosong tersedia pada build kode sumber saat ini, bukan pada v0.4.0. Ikuti [Hubungkan server model pertama Anda](docs/FIRST-RUN.md) untuk membangun Router, menjalankan `soulsteads-router setup init DIR`, dan membuka konsol lokal tanpa endpoint terkonfigurasi. Anda dapat mendaftarkan server model setelah siap; hingga saat itu Router tidak dapat melayani inferensi.

<a name="guides"></a>

## Panduan

- [Arsitektur](docs/ARCHITECTURE.md): batas komponen publik dan jalur permintaan.
- [Pengaturan](docs/SETUP.md): build, konfigurasi, permintaan pertama, dan penginstal layanan.
- [Kompatibilitas](docs/COMPATIBILITY.md): endpoint, format permintaan yang didukung, batasan.
- [Operasi](docs/OPERATIONS.md): status, kesehatan, tenggat, pemuatan ulang, dan pembaruan aman.
- [Kunci](docs/KEYS.md): penyimpanan verifikator, siklus hidup kredensial, pencadangan dan pemulihan.
- [Pengembangan](docs/DEVELOPMENT.md): pengujian, keterbatasan fixture yang diketahui, pemeriksaan rilis.
- [Migrasi](docs/MIGRATION.md): pindahkan klien yang sudah ada dengan aman, dengan rollback.
- [Paket Debian](docs/DEBIAN.md): bangun dan instal `.deb`.
- [Semua dokumentasi](docs/README.md): observabilitas, mode lanjutan, dan integrasi.

<a name="license-and-release-status"></a>

## Lisensi dan status rilis

Berlisensi berdasarkan [Lisensi Apache 2.0](LICENSE).

Ini adalah rilis awal. Tinjau [batas kompatibilitas](docs/COMPATIBILITY.md) dan verifikasi klien, model, serta rute Anda sebelum memigrasikan beban kerja yang ada.

<!-- Soulsteads project concept and direction: Scott Glover (scottgl@gmail.com). -->
