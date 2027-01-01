//! Only an invisible, private message-only test window. No foreground or game.
use super::*;
use std::{
    ptr::{null, null_mut},
    sync::Mutex,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::core::w;

#[test]
fn key_encoding_carries_scan_extended_and_transition_bits() {
    assert_eq!(
        key_messages(0x25, 0xe04b),
        Some([
            Message(WM_KEYDOWN, 0x25, 0x014b0001),
            Message(WM_KEYUP, 0x25, 0xc14b0001u32 as isize)
        ])
    );
    assert!(key_messages(0x25, 0).is_none());
    assert!(key_messages(0x25, 0xe14b).is_none());
}

#[test]
fn stale_or_wrong_completion_cannot_acknowledge_a_new_edge() {
    let hwnd = HWND_MESSAGE;
    assert!(!matching_client(hwnd, WS_EX_LAYOUTRTL, [12, 10]));
    WAITING.set(Some(Pending {
        id: 42,
        hwnd,
        msg: WM_KEYUP,
        result: None,
    }));
    unsafe {
        answered(hwnd, WM_KEYUP, 41, 0);
        answered(hwnd, WM_KEYDOWN, 42, 0);
        answered(null_mut(), WM_KEYUP, 42, 0);
    }
    assert_eq!(WAITING.get().unwrap().result, None);
    unsafe {
        answered(hwnd, WM_KEYUP, 42, 1);
        answered(hwnd, WM_KEYUP, 42, 0);
    }
    assert_eq!(WAITING.take().unwrap().result, Some(1));
}

static SEEN: Mutex<Vec<Message>> = Mutex::new(Vec::new());
unsafe extern "system" fn sink(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_KEYDOWN | WM_KEYUP => {
            if unsafe { InSendMessageEx(null()) } & ISMEX_CALLBACK == 0 {
                return 1;
            }
            if let Ok(mut seen) = SEEN.lock() {
                seen.push(Message(msg, w, l));
            }
            0
        }
        WM_APP => 1,
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

#[test]
fn private_window_receives_both_edges_and_nonzero_response_is_not_accepted() {
    let (tx, rx) = std::sync::mpsc::channel();
    let receiver = std::thread::spawn(move || unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(sink),
            hInstance: GetModuleHandleW(None).unwrap().0,
            lpszClassName: w!("SML.Test.WindowDelivery").0,
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let hwnd = CreateWindowExW(
            0,
            class.lpszClassName,
            null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            class.hInstance,
            null(),
        );
        assert!(!hwnd.is_null());
        tx.send(hwnd as usize).unwrap();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_CLOSE {
                break;
            }
            DispatchMessageW(&msg);
        }
        DestroyWindow(hwnd);
        UnregisterClassW(class.lpszClassName, class.hInstance);
    });
    let hwnd = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap() as HWND;
    let mouse = encode(Stroke::click(13, 7, [16, 10]).unwrap(), 0).unwrap();
    let key = key_messages(b'W', 0x11).unwrap();
    let delivered = mouse.into_iter().chain(key).all(|msg| transmit(hwnd, msg));
    let refused = !transmit(hwnd, Message(WM_APP, 0, 0));
    assert_ne!(unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) }, 0);
    receiver.join().unwrap();
    assert!(delivered && refused);
    assert_eq!(
        SEEN.lock().unwrap().as_slice(),
        [
            Message(WM_LBUTTONDOWN, 1, 0x7000d),
            Message(WM_LBUTTONUP, 0, 0x7000d),
            Message(WM_KEYDOWN, 87, 0x110001),
            Message(WM_KEYUP, 87, 0xc0110001u32 as isize)
        ]
    );
}
