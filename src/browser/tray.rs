//! Sistem tepsisi: "Kapatınca arka planda çalışmaya devam et" açıkken
//! pencere kapatılınca Julie kapanmaz, saatin yanındaki simgede bekler.
//! Simgeye tıklayınca pencere geri gelir; sağ tık menüsünden yeni sekme
//! açılır ya da Julie tamamen kapatılır.

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};

use tao::event_loop::EventLoopProxy;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    GetCursorPos, HWND_MESSAGE, LoadIconW, MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, TPM_BOTTOMALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_CONTEXTMENU, WM_NULL, WNDCLASSW,
};

use crate::UserEvent;
use crate::default_browser::wide;

/// Simgeye tıklanınca pencereye gelen ileti.
const CALLBACK: u32 = WM_APP + 7;
/// Simge klavyeyle seçildi (NIN_SELECT | NINF_KEY).
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const CMD_OPEN: usize = 1;
const CMD_NEW_TAB: usize = 2;
const CMD_QUIT: usize = 3;

/// Tepsi simgesinden gelen istek.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// Pencereyi geri getir.
    Open,
    NewTab,
    /// Julie'yi tamamen kapat.
    Quit,
    /// Windows gezgini yeniden başladı: simge yeniden eklenmeli.
    Recreate,
}

thread_local! {
    static PROXY: RefCell<Option<EventLoopProxy<UserEvent>>> = const { RefCell::new(None) };
    /// Gezgin yeniden başlayınca gelen ileti ("TaskbarCreated").
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn send(action: TrayAction) {
    PROXY.with(|p| {
        if let Some(proxy) = p.borrow().as_ref() {
            let _ = proxy.send_event(UserEvent::Tray(action));
        }
    });
}

pub struct Tray {
    hwnd: HWND,
    added: bool,
}

impl Tray {
    /// Görünmez ileti penceresini kurar ve simgeyi ekler.
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Option<Tray> {
        PROXY.with(|p| *p.borrow_mut() = Some(proxy));
        let class = wide("JulieTray");
        let hwnd = unsafe {
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            // İkinci kez kaydetmek başarısız olur ama sınıf zaten var.
            RegisterClassW(&wc);
            TASKBAR_CREATED
                .with(|t| t.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr())));
            CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                instance,
                null(),
            )
        };
        if hwnd.is_null() {
            crate::log::error("sistem tepsisi penceresi oluşturulamadı");
            return None;
        }
        let mut tray = Tray { hwnd, added: false };
        tray.add();
        Some(tray)
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = 1;
        data
    }

    /// Simgeyi ekler (gezgin yeniden başladıysa yeniden).
    pub fn add(&mut self) {
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = CALLBACK;
        // julie.exe'nin ikonu (kaynak 1).
        data.hIcon = unsafe { LoadIconW(GetModuleHandleW(null()), 1 as _) };
        copy(&mut data.szTip, "Julie");
        unsafe {
            if self.added {
                Shell_NotifyIconW(NIM_DELETE, &data);
            }
            self.added = Shell_NotifyIconW(NIM_ADD, &data) != 0;
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
        }
    }

    /// Simgenin üstünde kısa bir bilgi balonu gösterir.
    pub fn balloon(&self, title: &str, text: &str) {
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy(&mut data.szInfoTitle, title);
        copy(&mut data.szInfo, text);
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let data = self.data();
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &data);
            DestroyWindow(self.hwnd);
        }
    }
}

/// Yazıyı sabit boyutlu UTF-16 alana sığdırır (sonunda 0 kalır).
fn copy(dest: &mut [u16], text: &str) {
    let text: Vec<u16> = text.encode_utf16().take(dest.len() - 1).collect();
    dest[..text.len()].copy_from_slice(&text);
    dest[text.len()] = 0;
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == CALLBACK {
        // NOTIFYICON_VERSION_4: olay `lparam`'ın alt yarısında.
        match (lparam & 0xffff) as u32 {
            NIN_SELECT | NIN_KEYSELECT => send(TrayAction::Open),
            WM_CONTEXTMENU => unsafe { menu(hwnd) },
            _ => {}
        }
        return 0;
    }
    if msg != 0 && msg == TASKBAR_CREATED.with(Cell::get) {
        send(TrayAction::Recreate);
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe fn menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        AppendMenuW(menu, MF_STRING, CMD_OPEN, wide("Julie'yi aç").as_ptr());
        AppendMenuW(menu, MF_STRING, CMD_NEW_TAB, wide("Yeni sekme").as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, CMD_QUIT, wide("Julie'den çık").as_ptr());
        SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // Menü, dışına tıklanınca kapansın diye pencere öne alınır.
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            at.x,
            at.y,
            0,
            hwnd,
            null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        match cmd as usize {
            CMD_OPEN => send(TrayAction::Open),
            CMD_NEW_TAB => send(TrayAction::NewTab),
            CMD_QUIT => send(TrayAction::Quit),
            _ => {}
        }
    }
}

use super::{Browser, Power, drop_asks};
use crate::address::START_URL;

impl Browser {
    /// Ayara göre tepsi simgesini kurar ya da kaldırır (gizli pencerede
    /// hiç kurulmaz).
    pub(super) fn update_tray(&mut self) {
        let want = self.settings.keep_in_tray && !self.private;
        if want && self.tray.is_none() {
            self.tray = Tray::new(self.proxy.clone());
        } else if !want {
            self.tray = None;
        }
    }

    pub(super) fn tray_action(&mut self, action: TrayAction) {
        match action {
            TrayAction::Open => self.show_window(),
            TrayAction::NewTab => {
                // Eski öndeki sekme yeniden açılmasın: yeni sekme öne gelir.
                self.in_tray = false;
                self.show_window();
                self.open_tab(START_URL);
                self.chrome.borrow().focus_address();
            }
            TrayAction::Quit => self.quit = true,
            TrayAction::Recreate => {
                if let Some(tray) = &mut self.tray {
                    tray.add();
                }
            }
        }
    }

    /// Pencere kapatılmak istendi: tepsi açıksa pencere gizlenir, sekmeler
    /// bellekten çıkarılır (ses durur), Julie tepside bekler. `false`:
    /// Julie gerçekten kapanmalı.
    pub(super) fn hide_to_tray(&mut self) -> bool {
        if self.tray.is_none() || self.private {
            return false;
        }
        self.leave_fullscreen();
        self.window.set_visible(false);
        // En güncel adresler oturuma yazılsın.
        for tab in &mut self.tabs {
            if let Some(url) = tab.webview.as_ref().and_then(|w| w.url().ok()) {
                tab.url = url;
            }
        }
        self.save_session();
        self.clear_on_close();
        // İndirme yapan sekmeler kalır (WebView kapanırsa indirme durur).
        let downloading = self.downloading_tabs();
        for tab in &mut self.tabs {
            if downloading.contains(&tab.id) || tab.webview.is_none() {
                continue;
            }
            drop_asks(&self.asks, tab.id, None);
            tab.devtools = None;
            tab.webview = None;
            tab.power = Power::Discarded;
            tab.loading = false;
            tab.hidden_since = None;
        }
        self.in_tray = true;
        if !self.tray_told
            && let Some(tray) = &self.tray
        {
            tray.balloon(
                "Julie arka planda çalışıyor",
                "Açmak için simgeye tıkla. Tamamen kapatmak için sağ tıklayıp \"Julie'den çık\"ı seç.",
            );
            self.tray_told = true;
        }
        true
    }

    /// Pencereyi öne getirir; tepside bekliyorsa öndeki sekmeyi yeniden
    /// açar.
    pub(super) fn show_window(&mut self) {
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.set_focus();
        if self.in_tray {
            self.in_tray = false;
            self.activate(self.active);
            self.layout();
            self.sync_chrome();
        }
    }
}
