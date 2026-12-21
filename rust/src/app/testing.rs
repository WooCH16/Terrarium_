//! 앱 로직 시험이 함께 쓰는 것: 지워지는 임시 폴더.
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct Temp(pub String);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("terrarium-app-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("임시 폴더");
        Temp(dir.to_string_lossy().replace('\\', "/"))
    }
    pub fn path(&self, rest: &str) -> String {
        format!("{}/{rest}", self.0)
    }
    /// 부모 폴더를 만들고 쓴다.
    pub fn write(&self, rest: &str, text: impl AsRef<[u8]>) {
        let file = self.path(rest);
        std::fs::create_dir_all(std::path::Path::new(&file).parent().expect("부모")).expect("폴더");
        std::fs::write(file, text).expect("쓰기");
    }
    pub fn read(&self, rest: &str) -> String {
        std::fs::read_to_string(self.path(rest)).expect("읽기")
    }
    pub fn json(&self, rest: &str) -> Value {
        serde_json::from_str(&self.read(rest)).expect("JSON")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 저장소 루트
pub fn repo() -> String {
    format!("{}/..", env!("CARGO_MANIFEST_DIR").replace('\\', "/"))
}
