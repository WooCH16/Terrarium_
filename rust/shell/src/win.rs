//! 윈도우 API: 대화상자, safeStorage와 같은 암호화, 바깥 링크 열기, 지역 시각, 제목 표시줄 감추기, 하나만 뜨기.
use aes_gcm::aead::{rand_core::RngCore, Aead, OsRng};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use base64::Engine;
use serde_json::{json, Value};
use terrarium_harness::app::services::Safe;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{GetLastError, LocalFree, ERROR_ALREADY_EXISTS, FILETIME, HLOCAL, HWND, LPARAM, LRESULT, RECT, SYSTEMTIME, WPARAM};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX, OSVERSIONINFOW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Controls::{TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW, TD_INFORMATION_ICON, TD_WARNING_ICON};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetClientRect, GetSystemMetrics, GetWindowRect, MINMAXINFO, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW, SWP_NOACTIVATE, WM_GETMINMAXINFO, IsZoomed, SetForegroundWindow, SetWindowPos, ShowWindow, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CYFRAME, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_RESTORE, SW_SHOWNORMAL, WM_NCCALCSIZE,
};

/// Windows에 지금 등록된 PATH(이 컴퓨터, 이 사용자 차례). 앱을 켠 뒤 깐 프로그램의 폴더가 여기에 먼저 생긴다.
pub fn registered_paths() -> Vec<String> {
    let places = [(HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment")), (HKEY_CURRENT_USER, w!("Environment"))];
    places.into_iter().filter_map(|(root, key)| registered_path(root, key)).collect()
}
pub(crate) fn registered_path(root: HKEY, key: PCWSTR) -> Option<String> {
    let mut buf = vec![0u16; 32768];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(root, key, w!("Path"), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    // 변수를 푼 글이 원래 글보다 짧으면 size는 원래 길이이고 끝난 자리(NUL) 뒤에 원래 글의 꼬리가 남는다. 그래서 size를 믿지 않는다.
    // NUL이 든 PATH를 환경에 넣으면 앱이 죽는다(문제 110).
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..end]))
}

pub fn hwnd_of(raw: isize) -> HWND {
    HWND(raw as *mut core::ffi::c_void)
}

/// { type, title?, message, detail, buttons: [..], defaultId, cancelId } → 누른 단추의 번호
pub fn message_box(parent: isize, options: &Value) -> usize {
    let text = |k: &str| HSTRING::from(options.get(k).and_then(Value::as_str).unwrap_or(""));
    let title = HSTRING::from(options.get("title").and_then(Value::as_str).unwrap_or("Terrarium"));
    let (message, detail) = (text("message"), text("detail"));
    let labels: Vec<HSTRING> = options.get("buttons").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(HSTRING::from).collect();
    let buttons: Vec<TASKDIALOG_BUTTON> = labels.iter().enumerate().map(|(i, l)| TASKDIALOG_BUTTON { nButtonID: 100 + i as i32, pszButtonText: PCWSTR(l.as_ptr()) }).collect();
    let index = |k: &str| options.get(k).and_then(Value::as_u64).unwrap_or(0) as usize;
    let cancel = index("cancelId");
    let mut config = TASKDIALOGCONFIG { cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32, ..Default::default() };
    config.hwndParent = hwnd_of(parent);
    config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
    config.pszWindowTitle = PCWSTR(title.as_ptr());
    config.pszMainInstruction = PCWSTR(message.as_ptr());
    config.pszContent = PCWSTR(detail.as_ptr());
    config.cButtons = buttons.len() as u32;
    config.pButtons = buttons.as_ptr();
    config.nDefaultButton = windows::Win32::UI::Controls::TASKDIALOG_COMMON_BUTTON_FLAGS(0).0 + 100 + index("defaultId") as i32;
    config.Anonymous1.pszMainIcon = if options.get("type").and_then(Value::as_str) == Some("warning") { TD_WARNING_ICON } else { TD_INFORMATION_ICON };
    let mut pressed = 0i32;
    // 대화상자를 띄우지 못하면 취소로 본다(동의로 보지 않는다)
    let shown = unsafe { TaskDialogIndirect(&config, Some(&mut pressed), None, None) };
    match shown {
        Ok(()) if pressed >= 100 && ((pressed - 100) as usize) < labels.len() => (pressed - 100) as usize,
        _ => cancel,
    }
}

pub fn open_external(url: &str) {
    let url = HSTRING::from(url);
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(url.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// 지역 시각의 (월, 일, 시, 분)
pub fn local_time(sec: f64) -> (u32, u32, u32, u32) {
    let ticks = ((sec * 10_000_000.0) as i64).saturating_add(116_444_736_000_000_000).max(0) as u64;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    let ok = unsafe { FileTimeToSystemTime(&file, &mut utc).is_ok() && SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).is_ok() };
    if ok { (local.wMonth.into(), local.wDay.into(), local.wHour.into(), local.wMinute.into()) } else { (0, 0, 0, 0) }
}

/// 주 모니터 작업 영역의 (폭, 높이)(물리 픽셀)
pub fn work_area() -> Option<(i32, i32)> {
    let mut rect = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(std::ptr::from_mut(&mut rect).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.ok()?;
    Some((rect.right - rect.left, rect.bottom - rect.top))
}

pub fn memory() -> (f64, f64) {
    let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    match unsafe { GlobalMemoryStatusEx(&mut status) } {
        Ok(()) => (status.ullTotalPhys as f64, status.ullAvailPhys as f64),
        Err(_) => (0.0, 0.0),
    }
}

/// 같은 앱 데이터 폴더의 앱이 이미 있으면 그 창을 앞으로 가져오고 false.
pub fn single_instance(data_dir: &str) -> bool {
    let tag: String = data_dir.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let name = HSTRING::from(format!("Local\\TerrariumShell-{tag}"));
    let made = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) };
    // 손잡이는 프로세스가 끝날 때까지 둔다
    if made.is_ok() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR::null(), w!("Terrarium")) } {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        return false;
    }
    true
}

// ---- 흰 제목 표시줄 감추기: 좌·우·아래 테두리(크기 조절)는 그대로 두고 위만 화면이 차지한다 ----
unsafe extern "system" fn frame(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
    // 가장 작은 안쪽 크기 720×520(원본의 minWidth·minHeight). 화면이 더 작으면 화면에 맞춘다
    if msg == WM_GETMINMAXINFO {
        let out = DefSubclassProc(hwnd, msg, wparam, lparam);
        let info = &mut *(lparam.0 as *mut MINMAXINFO);
        let scale = f64::from(GetDpiForWindow(hwnd)) / 96.0;
        let (w, h) = frame_size(hwnd);
        info.ptMinTrackSize.x = ((720.0 * scale) as i32 + w).min(info.ptMaxTrackSize.x);
        info.ptMinTrackSize.y = ((520.0 * scale) as i32 + h).min(info.ptMaxTrackSize.y);
        return out;
    }
    if msg == WM_NCCALCSIZE && wparam.0 != 0 {
        let params = lparam.0 as *mut NCCALCSIZE_PARAMS;
        let top = (*params).rgrc[0].top;
        let _ = DefSubclassProc(hwnd, msg, wparam, lparam);
        let inset = if IsZoomed(hwnd).as_bool() { GetSystemMetrics(SM_CYFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER) } else { 0 };
        (*params).rgrc[0].top = top + inset;
        return LRESULT(0);
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}
pub fn hide_title_bar(raw: isize) {
    let hwnd = hwnd_of(raw);
    unsafe {
        let dark: i32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, std::ptr::from_ref(&dark).cast(), 4);
        let _ = SetWindowSubclass(hwnd, Some(frame), 1, 0);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
    }
}

/// 창과 안쪽의 크기 차이(테두리)
unsafe fn frame_size(hwnd: HWND) -> (i32, i32) {
    let (mut window, mut client) = (RECT::default(), RECT::default());
    if GetWindowRect(hwnd, &mut window).is_err() || GetClientRect(hwnd, &mut client).is_err() {
        return (0, 0);
    }
    (window.right - window.left - client.right, window.bottom - window.top - client.bottom)
}
pub fn set_client_size(raw: isize, width: i32, height: i32) {
    let hwnd = hwnd_of(raw);
    unsafe {
        let (w, h) = frame_size(hwnd);
        let _ = SetWindowPos(hwnd, None, 0, 0, width + w, height + h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

// ---- Electron safeStorage(윈도우)와 같은 모양 ----
// 열쇠: <앱 데이터>/Local State의 os_crypt.encrypted_key = base64("DPAPI" + DPAPI(32바이트)).
// 값: "v10" + 12바이트 nonce + AES-256-GCM(글, 태그 포함).
fn dpapi(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&input, PCWSTR::null(), None, None, None, 0, &mut output)
        } else {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut output)
        }
        .map_err(|e| e.message())?;
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(bytes)
    }
}

pub struct SafeStorage {
    pub data_dir: String,
}
impl SafeStorage {
    fn state_file(&self) -> String {
        format!("{}/Local State", self.data_dir)
    }
    /// 있으면 그 열쇠. create면 없을 때 새로 만들어 같은 모양으로 적는다.
    fn key(&self, create: bool) -> Result<Vec<u8>, String> {
        let b64 = base64::engine::general_purpose::STANDARD;
        let file = self.state_file();
        let mut state: Value = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
            Err(e) => return Err(e.to_string()),
        };
        if let Some(stored) = state.pointer("/os_crypt/encrypted_key").and_then(Value::as_str) {
            let wrapped = b64.decode(stored).map_err(|e| e.to_string())?;
            let sealed = wrapped.strip_prefix(b"DPAPI").ok_or("Local State의 열쇠 모양이 다릅니다")?;
            return dpapi(sealed, false);
        }
        if !create {
            return Err("열쇠가 없습니다".into());
        }
        let mut key = vec![0u8; 32];
        OsRng.fill_bytes(&mut key);
        let mut wrapped = b"DPAPI".to_vec();
        wrapped.extend(dpapi(&key, true)?);
        let object = state.as_object_mut().ok_or("Local State의 모양이 다릅니다")?;
        let crypt = object.entry("os_crypt").or_insert_with(|| json!({}));
        crypt.as_object_mut().ok_or("Local State의 모양이 다릅니다")?.insert("encrypted_key".into(), json!(b64.encode(wrapped)));
        std::fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string())?;
        std::fs::write(format!("{file}.tmp"), state.to_string()).map_err(|e| e.to_string())?;
        std::fs::rename(format!("{file}.tmp"), &file).map_err(|e| e.to_string())?;
        Ok(key)
    }
}
impl Safe for SafeStorage {
    fn available(&self) -> bool {
        dpapi(b"probe", true).is_ok()
    }
    fn encrypt(&self, text: &str) -> Result<Vec<u8>, String> {
        let key = self.key(true)?;
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let sealed = cipher.encrypt(Nonce::from_slice(&nonce), text.as_bytes()).map_err(|e| e.to_string())?;
        Ok([b"v10".as_slice(), &nonce, &sealed].concat())
    }
    fn decrypt(&self, bytes: &[u8]) -> Result<String, String> {
        let plain = match bytes.strip_prefix(b"v10") {
            Some(rest) if rest.len() >= 12 => {
                let key = self.key(false)?;
                let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
                cipher.decrypt(Nonce::from_slice(&rest[..12]), &rest[12..]).map_err(|e| e.to_string())?
            }
            // 옛 Electron: DPAPI로 바로
            _ => dpapi(bytes, false)?,
        };
        String::from_utf8(plain).map_err(|e| e.to_string())
    }
}

/// Windows 버전("10.0.26300"). 읽지 못하면 "0"
pub fn os_version() -> String {
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    match unsafe { RtlGetVersion(&mut info) } {
        0 => format!("{}.{}.{}", info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber),
        _ => "0".into(),
    }
}

/// 새 UUID(v4)
pub fn uuid() -> String {
    let mut b = [0u8; 16];
    OsRng.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}
