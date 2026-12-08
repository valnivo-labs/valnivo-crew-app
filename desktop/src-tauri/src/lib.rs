//! Caption colors for the Windows shell. The Desktop Window Manager call lives in `main.rs` and
//! builds only on Windows. This library is the plan those calls follow, so it can be tested here.

/// Kabil 8 Dec: the window frame follows the theme picked in Crew (light or dark), not a fixed dark one.
/// The page says which theme it shows; only these two words are accepted, and the last one is kept for the next start.
pub mod look {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Look {
        Dark,
        Light,
    }

    impl Look {
        /// The theme the page names; anything else is refused.
        pub fn parse(s: &str) -> Option<Look> {
            match s.trim() {
                "dark" => Some(Look::Dark),
                "light" => Some(Look::Light),
                _ => None,
            }
        }

        /// The theme kept from the last run; a missing or unreadable file means dark, the old default.
        pub fn saved(s: Option<&str>) -> Look {
            s.and_then(Look::parse).unwrap_or(Look::Dark)
        }

        pub fn word(self) -> &'static str {
            match self {
                Look::Dark => "dark",
                Look::Light => "light",
            }
        }

        /// The page background behind the window: #0a0b0d dark, #ffffff light (core.ts CX_THEME_COLOR).
        pub fn bg(self) -> (u8, u8, u8) {
            match self {
                Look::Dark => (0x0a, 0x0b, 0x0d),
                Look::Light => (0xff, 0xff, 0xff),
            }
        }

        /// Caption text that stays readable on that background.
        pub fn text(self) -> (u8, u8, u8) {
            match self {
                Look::Dark => (0xe9, 0xe9, 0xea),
                Look::Light => (0x16, 0x17, 0x1a),
            }
        }
    }

    /// Runs in the app's own page before it loads: tells the app the theme the page shows (`data-theme` on <html>), at
    /// start and on every change, including "system" following the computer. Only Valnivo Crew's own site may call it
    /// (capabilities/default.json); on other pages the call is refused and nothing happens.
    pub const PAGE_SCRIPT: &str = r#"(function () {
  var last = "";
  function tell() {
    var t = document.documentElement && document.documentElement.getAttribute("data-theme");
    if ((t !== "light" && t !== "dark") || t === last) return;
    var i = window.__TAURI_INTERNALS__;
    if (!i || typeof i.invoke !== "function") return;
    last = t;
    i.invoke("set_look", { look: t }).catch(function () { last = ""; });
  }
  function watch() {
    tell();
    new MutationObserver(tell).observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  }
  if (document.documentElement) watch(); else document.addEventListener("DOMContentLoaded", watch);
})();"#;

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_two_words() {
            assert_eq!(Look::parse("light"), Some(Look::Light));
            assert_eq!(Look::parse("dark\n"), Some(Look::Dark));
            assert_eq!(Look::parse("system"), None);
            assert_eq!(Look::parse(""), None);
        }

        #[test]
        fn nothing_saved_is_dark() {
            assert_eq!(Look::saved(None), Look::Dark);
            assert_eq!(Look::saved(Some("junk")), Look::Dark);
            assert_eq!(Look::saved(Some("light")), Look::Light);
        }

        #[test]
        fn colors_match_the_page() {
            assert_eq!(Look::Dark.bg(), (0x0a, 0x0b, 0x0d));
            assert_eq!(Look::Light.bg(), (0xff, 0xff, 0xff));
        }
    }
}

/// Windows caption colors. macOS never calls into this.
pub mod caption {
    use crate::look::Look;
    /// DWMWA_BORDER_COLOR.
    pub const ATTR_BORDER: u32 = 34;
    /// DWMWA_CAPTION_COLOR.
    pub const ATTR_CAPTION: u32 = 35;
    /// DWMWA_TEXT_COLOR.
    pub const ATTR_TEXT_COLOR: u32 = 36;
    /// DWMWA_USE_IMMERSIVE_DARK_MODE on Windows 10 20H1 and Windows 11.
    pub const ATTR_IMMERSIVE: u32 = 20;
    /// The same flag on Windows 10 builds that predate attribute 20.
    pub const ATTR_IMMERSIVE_OLD: u32 = 19;

    /// COLORREF is 0x00BBGGRR.
    pub fn color_ref(rgb: (u8, u8, u8)) -> u32 {
        (rgb.2 as u32) << 16 | (rgb.1 as u32) << 8 | rgb.0 as u32
    }

    pub fn bg_ref(look: Look) -> u32 {
        color_ref(look.bg())
    }

    pub fn text_ref(look: Look) -> u32 {
        color_ref(look.text())
    }

    /// A DWM call succeeded. A negative code means Windows refused the attribute.
    pub fn dwm_accepted(code: i32) -> bool {
        code >= 0
    }

    /// Calls to make, in order. `immersive_ok` means attribute 20 was accepted, so the older one is skipped.
    /// Whether the immersive flag asks for dark (1) or light (0).
    pub fn immersive(look: Look) -> u32 {
        u32::from(look == Look::Dark)
    }

    /// Caption, text and border are Windows 11. A refusal there still leaves the caption from 20 or 19 in the right mode.
    pub fn attempts(immersive_ok: bool, look: Look) -> Vec<(u32, u32)> {
        let mode = immersive(look);
        let mut steps = vec![(ATTR_IMMERSIVE, mode)];
        if !immersive_ok {
            steps.push((ATTR_IMMERSIVE_OLD, mode));
        }
        steps.push((ATTR_CAPTION, bg_ref(look)));
        steps.push((ATTR_TEXT_COLOR, text_ref(look)));
        steps.push((ATTR_BORDER, bg_ref(look)));
        steps
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn colors_match_the_console() {
            assert_eq!(bg_ref(Look::Dark), 0x000d_0b0a);
            assert_eq!(text_ref(Look::Dark), 0x00ea_e9e9);
            assert_eq!(bg_ref(Look::Light), 0x00ff_ffff);
            assert_eq!(text_ref(Look::Light), 0x001a_1716);
        }

        #[test]
        fn light_asks_for_a_light_caption() {
            let steps = attempts(false, Look::Light);
            assert_eq!(steps[0], (ATTR_IMMERSIVE, 0));
            assert_eq!(steps[1], (ATTR_IMMERSIVE_OLD, 0));
            assert!(steps.contains(&(ATTR_CAPTION, bg_ref(Look::Light))));
            assert!(steps.contains(&(ATTR_TEXT_COLOR, text_ref(Look::Light))));
        }

        #[test]
        fn windows_11_paints_caption_text_and_border() {
            let steps = attempts(true, Look::Dark);
            assert_eq!(steps[0], (ATTR_IMMERSIVE, 1));
            assert!(steps.contains(&(ATTR_CAPTION, bg_ref(Look::Dark))));
            assert!(steps.contains(&(ATTR_TEXT_COLOR, text_ref(Look::Dark))));
            assert!(steps.contains(&(ATTR_BORDER, bg_ref(Look::Dark))));
            assert!(!steps.iter().any(|(attr, _)| *attr == ATTR_IMMERSIVE_OLD));
        }

        #[test]
        fn older_windows_still_asks_for_the_page_color() {
            let steps = attempts(false, Look::Dark);
            assert_eq!(steps[1], (ATTR_IMMERSIVE_OLD, 1));
            assert!(steps.contains(&(ATTR_CAPTION, bg_ref(Look::Dark))));
            assert!(steps.contains(&(ATTR_TEXT_COLOR, text_ref(Look::Dark))));
            assert!(steps.contains(&(ATTR_BORDER, bg_ref(Look::Dark))));
        }

        #[test]
        fn a_refused_call_is_not_success() {
            assert!(dwm_accepted(0));
            assert!(!dwm_accepted(-2_147_024_809));
        }
    }
}
