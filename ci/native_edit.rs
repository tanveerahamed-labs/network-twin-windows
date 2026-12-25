//! Test-only Windows boundary. Never linked into a Network Twin executable.
//! All handles belong to this thread. Only known classes and bounded strings
//! cross the FFI boundary. No global input, clipboard or other window access.
#![deny(unsafe_op_in_unsafe_fn, clippy::undocumented_unsafe_blocks)]
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{
        COLOR_HIGHLIGHT, CreateFontW, DeleteObject, GetDC, GetPixel, GetSysColor, HFONT, ReleaseDC,
        UpdateWindow,
    },
    UI::{
        Controls::{EM_GETSEL, EM_POSFROMCHAR, EM_REPLACESEL, EM_SETSEL, EM_UNDO},
        Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_LEFT, VK_RIGHT},
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, DispatchMessageW, ES_AUTOHSCROLL, GetCaretPos,
            GetWindowTextW, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, SendMessageW,
            SetWindowTextW, TranslateMessage, WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_SETFONT, WS_BORDER,
            WS_CHILD, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
        },
    },
};
use windows_sys::core::w;

const LIMIT: usize = 512;
fn wide(value: &str) -> Vec<u16> {
    assert!(!value.chars().any(char::is_control));
    let mut v: Vec<_> = value.encode_utf16().collect();
    assert!(v.len() <= LIMIT);
    v.push(0);
    v
}

/// Owned HWNDs and HFONT are raw pointers. The type cannot cross threads.
pub struct Edit {
    parent: HWND,
    edit: HWND,
    font: HFONT,
}

impl Drop for Edit {
    fn drop(&mut self) {
        // SAFETY: creation and destruction occur on this same GUI thread.
        // DestroyWindow releases its children before the font can be deleted.
        unsafe {
            if !self.parent.is_null() && DestroyWindow(self.parent) == 0 {
                return;
            }
            if !self.font.is_null() {
                DeleteObject(self.font);
            }
        }
    }
}

impl Edit {
    pub fn open(text: &str) -> Self {
        let mut e = Self {
            parent: null_mut(),
            edit: null_mut(),
            font: null_mut(),
        };
        // SAFETY: stock Unicode window classes, immutable nul-terminated literals,
        // no application pointers, subclassing, callbacks or hidden ownership.
        unsafe {
            e.parent = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("Network Twin native text check"),
                WS_POPUP | WS_VISIBLE | WS_BORDER,
                32,
                64,
                932,
                138,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!e.parent.is_null());
            e.edit = CreateWindowExW(
                0,
                w!("EDIT"),
                w!(""),
                WS_VISIBLE | WS_CHILD | WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
                14,
                45,
                894,
                48,
                e.parent,
                null_mut(),
                null_mut(),
                null(),
            );
            assert!(!e.edit.is_null());
            e.font = CreateFontW(-19, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, w!("Segoe UI"));
            assert!(!e.font.is_null());
            SendMessageW(e.edit, WM_SETFONT, e.font as usize, 1);
            UpdateWindow(e.parent);
            UpdateWindow(e.edit);
            SetFocus(e.edit);
            assert!(IsWindowVisible(e.edit) != 0 && GetFocus() == e.edit);
        }
        e.set(text);
        e
    }
    pub fn set(&self, text: &str) {
        let v = wide(text);
        // SAFETY: the bounded UTF-16 buffer lives through the synchronous call.
        unsafe {
            assert_ne!(SetWindowTextW(self.edit, v.as_ptr()), 0);
        }
    }
    pub fn read(&self) -> String {
        let mut value = [0u16; LIMIT + 2];
        // SAFETY: capacity is given in UTF-16 units including space for the terminator.
        let size = unsafe { GetWindowTextW(self.edit, value.as_mut_ptr(), value.len() as i32) };
        assert!(size >= 0 && size as usize <= LIMIT);
        String::from_utf16(&value[..size as usize]).expect("valid logical text")
    }
    pub fn select(&self, start: usize, end: usize) {
        let text = self.read();
        let chars: Vec<_> = text.encode_utf16().collect();
        assert!(start <= end && end <= chars.len());
        assert!(
            String::from_utf16(&chars[..start]).is_ok()
                && String::from_utf16(&chars[..end]).is_ok()
        );
        // SAFETY: EM_SETSEL accepts these checked, nonnegative UTF-16 offsets by value.
        unsafe {
            SendMessageW(self.edit, EM_SETSEL, start, end as isize);
        }
        assert_eq!(self.range(), (start, end));
    }
    pub fn range(&self) -> (usize, usize) {
        // SAFETY: EM_GETSEL permits null output pointers. A 512-unit edit fits
        // both 16-bit fields. No foreign pointers are supplied or dereferenced.
        let r = unsafe { SendMessageW(self.edit, EM_GETSEL, 0, 0) } as usize;
        let (a, b) = (r & 65535, (r >> 16) & 65535);
        assert!(a <= b && b <= LIMIT);
        (a, b)
    }
    pub fn replace(&self, text: &str) {
        let v = wide(text);
        let (a, b) = self.range();
        assert!(self.read().encode_utf16().count() - (b - a) + v.len() - 1 <= LIMIT);
        // SAFETY: EM_REPLACESEL copies this nul-terminated string synchronously.
        unsafe {
            SendMessageW(self.edit, EM_REPLACESEL, 1, v.as_ptr() as isize);
        }
    }
    pub fn undo(&self) {
        // SAFETY: this message uses no pointers or additional arguments.
        unsafe {
            SendMessageW(self.edit, EM_UNDO, 0, 0);
        }
    }
    pub fn type_letter(&self, ch: char) {
        assert!(
            !ch.is_control() && ch.len_utf16() == 1 && self.read().encode_utf16().count() < LIMIT
        );
        // SAFETY: WM_CHAR receives one Unicode BMP code unit, by value.
        unsafe {
            SendMessageW(self.edit, WM_CHAR, ch as usize, 1);
        }
    }
    pub fn backspace(&self) {
        // SAFETY: the editor is focused and this message passes a scalar only.
        unsafe {
            SendMessageW(self.edit, WM_CHAR, 8, 1);
        }
    }
    pub fn x(&self, offset: usize) -> i32 {
        assert!(offset < self.read().encode_utf16().count());
        // SAFETY: standard EDIT uses a UTF-16 index in WPARAM and zero in LPARAM.
        let result = unsafe { SendMessageW(self.edit, EM_POSFROMCHAR, offset, 0) };
        assert_ne!(result, -1);
        i32::from(result as i16)
    }
    /// Find the highlighted part of one UTF-16 character on the owned EDIT.
    /// No pixels are retained. A missing highlight is an inconclusive reading.
    pub fn highlight_x(&self, index: usize) -> i32 {
        let anchor = self.x(index);
        self.select(index, index + 1);
        self.refresh();
        let mut mark = -1;
        // SAFETY: the acquired DC belongs only to the focused synthetic edit.
        // All sample locations are within its client area. Every exit after
        // acquisition releases that DC on the same thread before any assertion.
        let released = unsafe {
            let dc = GetDC(self.edit);
            assert!(!dc.is_null());
            let selection = GetSysColor(COLOR_HIGHLIGHT);
            for y in [3, 7, 12] {
                for (left, right) in [((anchor - 24).max(0), (anchor + 25).min(885)), (0, 885)] {
                    let mut lo = 885;
                    let mut hi = -1;
                    for x in left..right {
                        if GetPixel(dc, x, y) == selection {
                            lo = lo.min(x);
                            hi = hi.max(x);
                        }
                    }
                    if hi >= lo {
                        mark = (lo + hi) / 2;
                        break;
                    }
                }
                if mark >= 0 {
                    break;
                }
            }
            ReleaseDC(self.edit, dc)
        };
        assert_ne!(released, 0);
        mark
    }

    pub fn arrow(&self, left: bool) {
        let key = usize::from(if left { VK_LEFT } else { VK_RIGHT });
        // SAFETY: messages go synchronously to the owned control, never to the
        // system input stream. All parameters are scalar key values.
        unsafe {
            assert_eq!(GetFocus(), self.edit);
            SendMessageW(self.edit, WM_KEYDOWN, key, 1);
            SendMessageW(self.edit, WM_KEYUP, key, 0xc0000001_u32 as isize);
        }
    }
    pub fn caret(&self) -> i32 {
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: the current thread owns the focused edit and the POINT buffer.
        unsafe {
            assert_eq!(GetFocus(), self.edit);
            assert_ne!(GetCaretPos(&mut p), 0);
        }
        p.x
    }
    pub fn refresh(&self) {
        let mut msg = MSG::default();
        // SAFETY: restrict the queue to this fixture's own window tree. Messages
        // are dispatched synchronously while both the parent and edit are alive.
        unsafe {
            for _ in 0..64 {
                if PeekMessageW(&mut msg, self.parent, 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UpdateWindow(self.edit);
            assert_eq!(GetFocus(), self.edit);
        }
    }
}
