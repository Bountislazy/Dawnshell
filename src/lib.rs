//! Pustaka bersama DawnShell untuk daemon shell (`dawnshell`) dan aplikasi
//! pengaturan mandiri (`dawnshell-settings`).
pub mod bar;
pub mod capture;
pub mod cloud;
pub mod context_menu;
pub mod desktop;
pub mod dock;
pub mod dropbox;
pub mod easyeffects;
pub mod game_mode;
pub mod gdrive;
pub mod icons;
pub mod idle;
pub mod ipc;
pub mod island;
pub mod kitty;
pub mod matugen;
pub mod motion;
pub mod nextcloud;
pub mod popup;
pub mod s3;
pub mod screen_filter;
pub mod settings;
pub mod theme;
pub mod wallpaper_luma;
pub mod widgets;

#[cfg(target_os = "linux")]
pub fn configure_allocator() {
    extern "C" {
        fn mallopt(param: std::os::raw::c_int, value: std::os::raw::c_int) -> std::os::raw::c_int;
    }
    // `M_ARENA_MAX = -8` di glibc: batasi arena per-thread agar heap tidak membesar.
    const M_ARENA_MAX: std::os::raw::c_int = -8;
    unsafe {
        let _ = mallopt(M_ARENA_MAX, 2);
    }
}

#[cfg(not(target_os = "linux"))]
pub fn configure_allocator() {}

#[cfg(target_os = "linux")]
pub fn trim_heap() {
    extern "C" {
        fn malloc_trim(pad: usize) -> std::os::raw::c_int;
    }
    // Kembalikan halaman heap kosong ke kernel (aman di glibc maupun allocator lain).
    unsafe {
        let _ = malloc_trim(0);
    }
}

#[cfg(not(target_os = "linux"))]
pub fn trim_heap() {}

/// Pilih renderer GTK4 optimal untuk DawnShell:
/// - Default ke `vulkan`: di AMD RADV (ACO) tidak memuat `libLLVM.so` (~36 MB) dan berbagi satu
///   `VkDevice` lintas jendela (hemat ~50 MB RAM dibanding `gl`/`ngl`), tetap 100% akselerasi GPU.
/// - Menimpa `GSK_RENDERER=gl` bawaan sesi compositor agar hemat RAM selalu aktif saat boot.
/// - Tetap dapat di-override eksplisit lewat `DAWNSHELL_RENDERER=gl|cairo|vulkan` atau
///   `GSK_RENDERER=cairo`.
pub fn configure_renderer() {
    if let Ok(explicit) = std::env::var("DAWNSHELL_RENDERER") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            std::env::set_var("GSK_RENDERER", trimmed);
            return;
        }
    }
    match std::env::var("GSK_RENDERER").ok().as_deref() {
        None | Some("") | Some("gl") | Some("ngl") => {
            std::env::set_var("GSK_RENDERER", "vulkan");
        }
        Some(_) => {}
    }
}
