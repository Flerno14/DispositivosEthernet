use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{Foundation::HWND, UI::Controls::Dialogs::*};

pub(super) fn choose(frame: &eframe::Frame, report: bool) -> Result<Option<String>, String> {
    let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|w| w.as_raw()) else {
        return Err("Janela principal indisponível para exportação.".into());
    };
    save(handle.hwnd.get() as HWND, report)
}

fn save(owner: HWND, report: bool) -> Result<Option<String>, String> {
    dialog_file(owner, if report { Kind::Batch } else { Kind::Inventory })
}
pub(super) fn import(frame: &eframe::Frame) -> Result<Option<String>, String> {
    let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|w| w.as_raw()) else {
        return Err("Janela indisponível.".into());
    };
    dialog_file(handle.hwnd.get() as HWND, Kind::Import)
}
pub(super) fn backups(frame: &eframe::Frame) -> Result<Option<String>, String> {
    let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|w| w.as_raw()) else {
        return Err("Janela indisponível.".into());
    };
    dialog_file(handle.hwnd.get() as HWND, Kind::Backups)
}
pub(super) fn connections(frame: &eframe::Frame) -> Result<Option<String>, String> {
    let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|w| w.as_raw()) else {
        return Err("Janela indisponível.".into());
    };
    dialog_file(handle.hwnd.get() as HWND, Kind::Connections)
}
enum Kind {
    Import,
    Inventory,
    Batch,
    Backups,
    Connections,
}
fn dialog_file(owner: HWND, kind: Kind) -> Result<Option<String>, String> {
    let open = matches!(kind, Kind::Import);
    let (prefix, title) = match kind {
        Kind::Connections => ("Conectividade", "Exportar relatório de conectividade"),
        Kind::Backups => ("Backups", "Exportar relatório de backups"),
        Kind::Batch => ("Relatorio-lote", "Exportar relatório do lote"),
        Kind::Inventory | Kind::Import => ("Inventario", "Exportar inventário"),
    };
    let stamp = super::activity::now()
        .replace(' ', "-")
        .replace(['-', ':'], "");
    let name = format!("{prefix}-{}-{}.csv", &stamp[..8], &stamp[8..]);
    let mut buffer = vec![0u16; 32768];
    for (out, c) in buffer.iter_mut().zip(name.encode_utf16()) {
        *out = c;
    }
    if open {
        buffer.fill(0)
    }
    let title: Vec<u16> = (if open {
        "Importar plano de rede"
    } else {
        title
    })
    .encode_utf16()
    .chain([0])
    .collect();
    let filter: Vec<u16> = (if open {
        "Plano de rede (*.csv, *.xlsx)\0*.csv;*.xlsx\0\0"
    } else {
        "CSV (*.csv)\0*.csv\0\0"
    })
    .encode_utf16()
    .collect();
    let ext: Vec<u16> = "csv\0".encode_utf16().collect();
    // The window and all UTF-16 buffers outlive this synchronous modal call.
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: title.as_ptr(),
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: 1,
        lpstrDefExt: ext.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_PATHMUSTEXIST
            | (if open {
                OFN_FILEMUSTEXIST
            } else {
                OFN_OVERWRITEPROMPT
            })
            | OFN_NOCHANGEDIR,
        ..unsafe { std::mem::zeroed() }
    };
    if unsafe {
        if open {
            GetOpenFileNameW(&mut dialog)
        } else {
            GetSaveFileNameW(&mut dialog)
        }
    } == 0
    {
        return match unsafe { CommDlgExtendedError() } {
            0 => Ok(None),
            code => Err(format!(
                "Falha ao abrir o seletor de arquivo (Windows {code:#x})."
            )),
        };
    }
    let n = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16(&buffer[..n])
        .map(Some)
        .map_err(|_| "Caminho de destino inválido.".into())
}

#[cfg(test)]
#[test]
#[ignore = "Opens and cancels real Windows dialogs in an interactive desktop"]
fn windows_csv_owner_and_cancel() {
    use std::{ptr::null_mut, thread, time::Duration};
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*,
    };
    let class: Vec<_> = "STATIC\0".encode_utf16().collect();
    let title: Vec<_> = "Teste de exportação 6.13.1\0".encode_utf16().collect();
    unsafe {
        let parent = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            100,
            100,
            480,
            280,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        );
        assert!(!parent.is_null());
        for report in [false, true] {
            let id = parent as usize;
            let observer = thread::spawn(move || {
                let owner = id as HWND;
                for _ in 0..160 {
                    thread::sleep(Duration::from_millis(50));
                    let child = GetLastActivePopup(owner);
                    if child != owner
                        && !child.is_null()
                        && IsWindowVisible(child) != 0
                        && GetWindow(child, GW_OWNER) == owner
                    {
                        let mut label = [0u16; 128];
                        let n = GetWindowTextW(child, label.as_mut_ptr(), 128);
                        let caption = String::from_utf16_lossy(&label[..n as usize]);
                        if !caption.starts_with("Exportar") {
                            continue;
                        }
                        let modal = IsWindowEnabled(owner) == 0;
                        let mut above = GetWindow(owner, GW_HWNDPREV);
                        while !above.is_null() && above != child {
                            above = GetWindow(above, GW_HWNDPREV);
                        }
                        PostMessageW(child, WM_CLOSE, 0, 0);
                        return modal && above == child;
                    }
                }
                false
            });
            let outcome = save(parent, report);
            assert!(observer.join().unwrap());
            assert_eq!(outcome, Ok(None));
            assert_ne!(IsWindowEnabled(parent), 0);
        }
        DestroyWindow(parent);
    }
}
