//! Yeni sekme hızlı açılsın diye arka planda hazır bekleyen başlangıç
//! sayfası. Yeni sekme açılınca bu sayfa sekmeye verilir; motorun
//! hazırlanmasını beklemeden hemen görünür. Ardından birkaç saniye sonra
//! yenisi hazırlanır.

use std::time::Duration;

use wry::WebView;

use super::{Browser, TabState};
use crate::UserEvent;
use crate::address::{self, START_URL};

/// Yedek sayfanın hazırlanmasından önceki bekleme (açılışı ya da yeni
/// sekmeyi yavaşlatmasın).
const PREPARE_AFTER: Duration = Duration::from_secs(3);

pub(super) struct Spare {
    id: u64,
    filter: TabState,
    webview: WebView,
    /// Sayfanın başlığı (yedekteyken gelen `TitleChanged`).
    title: String,
}

impl Browser {
    /// Birazdan yedek sayfa hazırlansın.
    pub(super) fn schedule_spare(&self) {
        if self.spare.is_some() {
            return;
        }
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            std::thread::sleep(PREPARE_AFTER);
            let _ = proxy.send_event(UserEvent::PrepareSpare);
        });
    }

    pub(super) fn prepare_spare(&mut self) {
        if self.spare.is_some() {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let filter = TabState::default();
        let Ok(webview) = self.try_create_webview(id, Some(START_URL), &filter) else {
            return;
        };
        let _ = webview.set_visible(false);
        self.spare = Some(Spare {
            id,
            filter,
            webview,
            title: String::new(),
        });
    }

    /// Yedek sayfanın başlığı geldiyse saklar (`true`).
    pub(super) fn spare_title(&mut self, id: u64, title: &str) -> bool {
        match &mut self.spare {
            Some(spare) if spare.id == id => {
                spare.title = title.to_string();
                true
            }
            _ => false,
        }
    }

    /// Yedek sayfa eskidi (yer imleri, tema değişti): atılır, yenisi
    /// hazırlanır.
    pub(super) fn drop_spare(&mut self) {
        if self.spare.take().is_some() {
            self.schedule_spare();
        }
    }

    /// Yeni açılan başlangıç sayfası sekmesine yedek sayfayı verir.
    pub(super) fn adopt_spare(&mut self, index: usize) {
        if !address::is_start_page(&self.tabs[index].url) {
            return;
        }
        if let Some(spare) = self.spare.take() {
            // Pencere o arada boyut değiştirmiş olabilir.
            let _ = spare.webview.set_bounds(self.content_bounds());
            let tab = &mut self.tabs[index];
            tab.id = spare.id;
            tab.filter = spare.filter;
            tab.webview = Some(spare.webview);
            tab.title = spare.title;
        }
        self.schedule_spare();
    }
}
