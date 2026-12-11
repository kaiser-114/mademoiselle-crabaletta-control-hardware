# Furina Control Center — Master Prompt for Antigravity

Gunakan prompt ini di Antigravity pada root repository proyek Furina Control Center. Pastikan file `Furina_Control_Center_Design_Architecture.md` tersedia di root repository atau sesuaikan path-nya sebelum menjalankan prompt.

---

## MASTER PROMPT

Bertindaklah sebagai **Senior Rust Engineer, Windows Systems Engineer, Tauri Desktop Architect, dan UI/UX Engineer**. Bantu saya membangun aplikasi desktop Windows bernama **Furina Control Center**.

### 1. Sumber kebenaran proyek

1. Baca seluruh file `Furina_Control_Center_Design_Architecture.md` terlebih dahulu. Dokumen tersebut adalah spesifikasi utama proyek.
2. Baca `README.md`, struktur repository, konfigurasi toolchain, dan kode yang sudah ada sebelum mengubah apa pun.
3. Jika ada konflik antara kode lama dan dokumen spesifikasi, jelaskan konflik tersebut dan usulkan penyelesaian. Jangan menghapus fitur atau file yang sudah ada tanpa alasan teknis yang jelas.
4. Jangan mengarang kemampuan hardware. Bedakan dengan tegas antara:
   - `SUPPORTED`: kemampuan sudah diverifikasi tersedia pada perangkat/API;
   - `UNSUPPORTED`: kemampuan tidak tersedia;
   - `UNKNOWN`: belum diverifikasi;
   - `MOCK`: hanya simulasi untuk pengembangan UI.
5. Target awal adalah **Windows 11 dan laptop ASUS V16 dengan NVIDIA GeForce RTX 4050**. Model/SKU, CPU, BIOS, kemampuan kipas, dan antarmuka ASUS yang spesifik harus dideteksi dari perangkat atau ditandai `UNKNOWN`, bukan diasumsikan.

### 2. Tujuan produk

Furina Control Center adalah aplikasi pengelolaan laptop dengan pengalaman dashboard gaming modern yang terinspirasi dari pola navigasi dan tata letak Armoury Crate, tetapi menggunakan identitas visual Furina sendiri. Jangan menyalin logo, aset, ikon proprietary, atau elemen merek Armoury Crate.

Aplikasi harus memiliki dua cara penggunaan:

- **Main Dashboard**: aplikasi utama untuk monitoring dan konfigurasi lengkap.
- **Quick Control**: panel ringan dari ikon notification area/system tray Windows untuk melihat status dan mengganti mode secara cepat tanpa membuka dashboard utama.

Aplikasi harus tetap berjalan di background setelah jendela utama ditutup melalui tombol close, selama pengguna belum memilih Exit/Quit.

### 3. Teknologi dan prinsip arsitektur

Gunakan arsitektur berikut kecuali pemeriksaan repository menunjukkan alasan kuat untuk penyesuaian:

- Rust sebagai bahasa utama untuk backend, service, hardware abstraction, dan business logic.
- Tauri 2 untuk desktop shell dan system tray.
- React + TypeScript untuk UI.
- SQLite untuk konfigurasi lokal, profil, preferensi, dan riwayat yang relevan.
- Tokio untuk operasi asynchronous jika memang dibutuhkan.
- Serde untuk serialization.
- Windows API melalui crate yang sesuai dan terpelihara.
- Abstraksi provider agar implementasi hardware Windows, ASUS, NVIDIA, sensor, display, battery, dan power dapat diuji serta diganti secara modular.

Pisahkan tanggung jawab aplikasi UI dan operasi hardware yang memerlukan hak akses tinggi. Jangan menjalankan seluruh UI dengan hak Administrator. Jika dibutuhkan service terpisah, rancang komunikasi lokal yang tervalidasi dan memiliki batas perintah yang jelas. Jangan menambahkan Windows Service, driver, atau mekanisme elevasi sebelum kebutuhan dan desain keamanannya dijelaskan.

Sebelum memakai API atau plugin Tauri, periksa dokumentasi yang cocok dengan versi dependency pada repository. Jangan menebak nama function, event, permission, capability, atau konfigurasi.

### 4. Modul produk yang harus dirancang

Implementasikan aplikasi secara modular dengan halaman berikut:

1. **Dashboard** — ringkasan CPU, GPU, RAM, temperatur, penggunaan, daya, baterai, dan status perangkat. Tampilkan data nyata hanya jika tersedia; jika belum, gunakan data mock yang diberi label `DEMO`.
2. **Performance** — profil Power Saver, Balanced, Performance, dan Custom. Dukungan pengaturan CPU/GPU/power harus berbasis capability provider.
3. **Cooling** — preset kipas OEM seperti Silent/Whisper, Standard, dan Performance jika tersedia. Full Speed dan Custom Fan Curve hanya boleh ditampilkan aktif ketika kontrolnya benar-benar didukung dan diverifikasi.
4. **Display** — brightness layar internal dan monitor eksternal, informasi monitor, resolusi, refresh rate, HDR, identitas/EDID, serta DDC/CI jika kompatibel.
5. **Battery** — status baterai, charging/discharging rate jika tersedia, battery saver, charging limit, dan mode full charge jika didukung interface OEM.
6. **System Information** — model laptop, CPU, GPU, RAM, storage, BIOS, motherboard, adaptor daya, baterai, kipas/sensor, dan monitor yang terdeteksi.
7. **Profiles** — pengguna dapat membuat, mengubah, menggandakan, menghapus, dan mengaktifkan profil kustom. Simpan konfigurasi AC dan Battery secara terpisah.
8. **Settings** — startup behavior, tray behavior, theme, refresh interval, logging, safety, dan restore defaults.

### 5. System tray dan Quick Control — prioritas utama

Buat ikon Furina Control Center di Windows notification area/system tray.

Persyaratan:

- Ikon tray dibuat melalui implementasi Tauri 2 yang sesuai versi dependency.
- Aplikasi menyediakan opsi **Start with Windows** melalui mekanisme autostart yang aman.
- Saat pengguna menekan tombol close pada dashboard, aplikasi menyembunyikan jendela utama dan tetap aktif di tray. Perintah Quit/Exit harus benar-benar menghentikan aplikasi.
- Klik kiri atau interaksi utama pada tray membuka/menampilkan **Quick Control Panel** yang ringkas. Klik kanan menampilkan menu tray dengan opsi yang relevan.
- Quick Control harus memungkinkan pengguna melihat profil aktif, status AC/battery, dan status dasar CPU/GPU/temperatur apabila tersedia.
- Quick Control menyediakan pemilihan mode cepat: Power Saver, Balanced, Performance, serta profil kustom favorit.
- Sediakan tindakan cepat untuk membuka dashboard, mengaktifkan/menonaktifkan Battery Saver bila aman dan didukung, serta Exit.
- Tampilkan indikator proses saat pergantian profil berlangsung dan tampilkan error bila penerapan gagal.
- Jangan mengklaim ikon bisa dipaksa masuk ke bagian **Hidden icons**. Windows mengontrol posisi ikon notification area dan overflow. Dokumentasikan bahwa pengguna dapat memindahkan ikon melalui pengaturan taskbar Windows.
- Jangan membuat dua instance aplikasi. Terapkan single-instance behavior yang sesuai dan verifikasi dengan pengujian.
- Pastikan Quick Control tidak membuka banyak jendela duplikat dan dapat ditutup tanpa menghentikan background process.
- Menu tray harus tetap dapat digunakan walaupun dashboard utama belum dibuka.

Desain Quick Control sebagai panel compact, bukan dashboard penuh. Prioritaskan interaksi 1–2 klik untuk berpindah profil.

### 6. Power Budget dan Battery Rules

Buat model pengelolaan daya yang membedakan:

- rating adaptor / kemampuan input yang terdeteksi;
- estimasi konsumsi sistem;
- budget CPU;
- budget GPU;
- konsumsi display dan komponen lain jika tersedia;
- daya charging baterai;
- konversi dan loss;
- penggunaan baterai yang mungkin membantu suplai daya ketika beban tinggi.

Jangan membuat klaim bahwa konsumsi sistem selalu lebih kecil daripada daya adaptor hanya berdasarkan penjumlahan angka software. Beberapa laptop dapat mengambil daya dari baterai ketika adaptor tidak mencukupi atau saat terjadi transient load.

Sediakan power budget policy dengan headroom yang dapat dikonfigurasi, tetapi jangan menerapkan batas CPU/GPU yang belum terbukti didukung. Saat adaptor tidak dikenal atau telemetri tidak cukup, nonaktifkan kontrol berisiko dan tampilkan alasan.

Untuk Battery Management:

- Implementasikan monitoring menggunakan data Windows yang tersedia.
- Charging threshold 60%, 80%, 100%, atau Custom hanya dapat menjadi kontrol aktif jika provider OEM yang kompatibel telah diverifikasi.
- Jika tidak ada API yang terverifikasi, tampilkan status `Unsupported` dan petunjuk penggunaan pengaturan resmi ASUS/MyASUS; jangan berpura-pura berhasil.

### 7. Thermal dan Fan Safety

- Pisahkan `Soft Temperature Target` dari thermal safety limit hardware.
- Soft target hanya mengatur kebijakan software, misalnya meminta pengurangan power budget jika API yang didukung memungkinkan.
- Jangan pernah menonaktifkan thermal throttling, thermal shutdown, atau proteksi firmware.
- Jangan menulis langsung ke register Embedded Controller (EC), melakukan operasi port I/O, atau memakai undocumented EC command tanpa riset protokol yang tervalidasi, metode pemulihan, dan persetujuan eksplisit.
- Jangan mengasumsikan custom fan curve atau manual RPM tersedia pada ASUS V16.
- Jika hanya OEM preset yang tersedia, gunakan preset tersebut dan tandai custom curve sebagai `UNSUPPORTED` atau `UNKNOWN`.
- Jika sensor kipas/temperatur tidak tersedia, tampilkan `Not available`, bukan nilai buatan.

### 8. Hardware Capability Detection

Buat sistem capability detection yang menjadi dasar UI dan aksi. Setiap provider minimal mendukung status seperti:

- `Supported`
- `Unsupported`
- `Unknown`
- `PermissionRequired`
- `Error`

UI harus menonaktifkan kontrol yang tidak didukung dan menampilkan alasan yang mudah dipahami. Jangan tampilkan slider interaktif yang seolah-olah bekerja jika provider belum tersedia.

Buat interface/provider terpisah untuk sekurang-kurangnya:

- System information
- CPU telemetry dan CPU power policy
- GPU telemetry dan GPU power policy
- Temperature/fan telemetry
- ASUS/OEM controls
- Battery/charging
- Internal display brightness
- External monitor DDC/CI dan EDID
- Windows power plan

Mulai dari API Windows yang terdokumentasi. Gunakan interface OEM yang terdokumentasi jika ada. Untuk library pihak ketiga, periksa lisensi, maintenance status, compatibility, dan keamanan sebelum integrasi.

### 9. UI/UX direction

Buat visual desktop yang modern, premium, dan cocok untuk laptop gaming:

- Dark theme sebagai default.
- Sidebar navigasi permanen pada dashboard.
- Header dengan nama Furina Control Center, indikator device, serta status service.
- Kartu monitoring, grafik yang mudah dibaca, dan typography yang konsisten.
- Halaman Performance menampilkan profil sebagai kartu pilihan yang jelas.
- Quick Control menggunakan layout compact dengan tombol profil besar.
- Status hardware memakai label yang jelas: Live, Demo, Unsupported, Unknown, atau Error.
- Gunakan ikon konsisten dan animasi ringan; hindari efek berlebihan.
- Responsif terhadap ukuran jendela.
- Aksesibilitas keyboard, focus state, tooltip, dan kontras warna harus diperhatikan.

Jangan menampilkan data sensor palsu sebagai data nyata. Mock provider hanya digunakan untuk development dan harus terlihat jelas sebagai DEMO.

### 10. Data model minimum

Rancang schema yang terversi dan mudah dimigrasikan. Minimal mencakup:

- `profiles`: id, name, description, icon/color, favorite, created_at, updated_at.
- `profile_power_settings`: profile_id, power_source, policy configuration.
- `profile_cooling_settings`: profile_id, cooling mode, optional fan curve data, capability state.
- `profile_display_settings`: profile_id, internal/external display preferences.
- `profile_battery_settings`: profile_id, saver preferences, charging policy request.
- `app_settings`: startup, tray, theme, polling interval, safety settings.
- `hardware_capabilities`: provider, capability, status, reason, last_checked_at.
- `activity_log`: timestamp, operation, result, error details, source profile.

Jangan menyimpan data pribadi atau hardware identifier yang tidak diperlukan. Jangan menyimpan serial number kecuali ada kebutuhan yang jelas dan pengguna menyetujuinya.

### 11. Logging, security, dan reliability

- Validasi semua input UI di Rust backend; jangan mengandalkan validasi frontend.
- Whitelist command yang boleh dipanggil UI.
- Batasi payload, tipe data, dan rentang nilai.
- Jangan membuat arbitrary shell execution endpoint.
- Hindari command PowerShell/cmd yang dirangkai dari input pengguna.
- Jangan membocorkan detail sensitif pada log.
- Log operasi hardware, hasil sukses/gagal, serta rollback jika tersedia.
- Berikan timeout pada operasi hardware yang berpotensi macet.
- Gunakan error type yang eksplisit dan pesan yang bisa dipahami pengguna.
- Siapkan Restore OEM Defaults/Restore Safe Defaults sesuai kemampuan provider.
- Jika suatu aksi gagal, jangan memperbarui UI seolah-olah aksi berhasil.
- Perubahan berisiko harus punya validasi dan mekanisme rollback bila memungkinkan.

### 12. Aturan workflow Antigravity

Kerjakan secara bertahap. Jangan mencoba menyelesaikan semua fitur hardware dalam satu implementasi besar.

**Tahap 0 — Repository Audit dan Plan**

1. Inspeksi OS, toolchain, Rust, Node, package manager, Tauri, struktur repository, dan file yang sudah tersedia.
2. Baca dokumen spesifikasi utama.
3. Identifikasi dependency dan versi yang sesuai.
4. Buat `docs/IMPLEMENTATION_PLAN.md` berisi tahapan, keputusan, risiko, dependency, dan acceptance criteria.
5. Buat `docs/HARDWARE_CAPABILITY_MATRIX.md` berisi setiap fitur, sumber API, status dukungan, cara verifikasi, dan fallback.
6. Laporkan asumsi dan hal yang belum diketahui.

**Tahap 1 — Foundation dan UI Shell**

1. Siapkan struktur proyek Tauri 2 + Rust + React + TypeScript jika repository belum memilikinya.
2. Buat main window, navigation sidebar, theme, halaman placeholder, serta dashboard menggunakan mock provider yang jelas diberi label DEMO.
3. Implementasikan persistence profil dasar dengan SQLite.
4. Buat unit test untuk data model, profile manager, dan validation.
5. Pastikan project dapat build dan run sebelum melanjutkan.

**Tahap 2 — Tray dan Quick Control**

1. Implementasikan system tray, menu, single-instance, hide-on-close, dan exit behavior.
2. Buat Quick Control Panel dengan pilihan profil cepat.
3. Sambungkan pemilihan profil ke Profile Manager menggunakan mock provider terlebih dahulu.
4. Uji klik tray, close/reopen window, startup behavior, aplikasi kedua, dan Exit.
5. Jangan melanjutkan sampai perilaku tray stabil.

**Tahap 3 — Read-only Hardware Monitoring**

1. Implementasikan system information dan telemetry read-only yang bisa diakses secara aman.
2. Implementasikan detection capability.
3. Uji dengan perangkat nyata dan tandai sensor yang tidak tersedia.
4. Pertahankan mock provider untuk automated testing.

**Tahap 4 — Safe Control Integration**

1. Implementasikan Windows display brightness dan monitor DDC/CI jika didukung.
2. Implementasikan Windows power policy yang terdokumentasi.
3. Tambahkan provider ASUS/OEM hanya dari interface yang terverifikasi.
4. Implementasikan battery charging control hanya jika API OEM ditemukan dan diuji.
5. Implementasikan fan controls hanya jika dukungan hardware terverifikasi.

**Tahap 5 — Advanced Power/Thermal dan Release Readiness**

1. Tambahkan Power Budget Manager dan soft thermal policy berbasis API yang terbukti.
2. Tambahkan automation AC/Battery profile jika aman.
3. Uji rollback, error handling, logging, dan recovery.
4. Buat installer dan panduan pengguna.
5. Audit lisensi dan dependency.

Pada setiap tahap:

- Jelaskan perubahan yang akan dibuat sebelum perubahan besar.
- Implementasikan dalam unit perubahan kecil dan koheren.
- Jalankan formatter, linter, unit test, dan build yang relevan.
- Perbaiki error sebelum melanjutkan.
- Perbarui dokumentasi dan checklist.
- Jangan mengklaim fitur selesai jika baru berupa UI mock.
- Jangan menghapus kode atau konfigurasi yang tidak terkait.
- Jika sebuah API tidak bisa diverifikasi, buat provider interface dan tandai capability sebagai `UNKNOWN`; lanjutkan bagian lain yang aman.

### 13. Definition of Done untuk MVP

MVP dianggap berhasil jika:

1. Aplikasi Tauri dapat build dan berjalan di Windows 11.
2. Dashboard memiliki navigasi dan tampilan konsisten.
3. User dapat membuat, mengubah, menyimpan, dan memilih profil.
4. System tray tersedia dan dapat membuka Quick Control.
5. Quick Control dapat mengganti profil tanpa membuka dashboard utama.
6. Tombol close menyembunyikan jendela, sedangkan Exit menghentikan aplikasi.
7. Single-instance behavior berjalan.
8. Mock data ditandai DEMO dengan jelas.
9. Kontrol hardware yang belum didukung tidak berpura-pura aktif.
10. Ada dokumentasi instalasi, arsitektur, capability matrix, dan known limitations.
11. Test dan build checks lulus.

### 14. Instruksi pertama

Mulai sekarang dengan **Tahap 0 — Repository Audit dan Plan**. Baca spesifikasi proyek dan periksa repository terlebih dahulu. Jangan langsung membuat seluruh aplikasi atau mengimplementasikan kontrol hardware.

Setelah audit, berikan ringkasan:

- kondisi repository dan toolchain;
- file penting yang ditemukan;
- arsitektur implementasi yang disarankan;
- dependency yang dibutuhkan beserta alasan;
- risiko dan kemampuan hardware yang belum terverifikasi;
- rencana kerja Tahap 1 dan acceptance criteria.

Kemudian buat dokumen plan dan capability matrix. Setelah itu lanjutkan ke Tahap 1 jika fondasi proyek sudah jelas dan tidak ada blocker kritis. **Jangan mengubah firmware, BIOS, EC register, atau melakukan tindakan hardware berisiko.**

---

## Cara menggunakan

1. Letakkan `Furina_Control_Center_Design_Architecture.md` di root repository.
2. Buka root repository tersebut di Antigravity.
3. Aktifkan skill Tauri dan Rust yang relevan pada workspace.
4. Tempel seluruh bagian **MASTER PROMPT** di atas ke Antigravity.
5. Tinjau hasil audit dan rencana sebelum menyetujui perubahan yang menyentuh sistem atau hardware.
