// terrarium-harness.exe에 제품 이름과 버전을 적는다(코드 서명이 요구한다: docs/plans/plan-code-signing.md). 버전은 app/package.json 하나에서 읽는다.
// 이 크레이트는 라이브러리로도 쓰이므로(rust/shell) 그 실행 파일 하나에만 붙인다. 라이브러리에 붙으면 Terrarium.exe의 것과 겹친다.
use winresource::{VersionInfo, WindowsResource};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../app/package.json");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    let text = std::fs::read_to_string("../app/package.json").expect("app/package.json");
    let version = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|p| p["version"].as_str().map(str::to_string)).expect("version");
    let mut parts = version.split(['.', '-', '+']).map(|n| n.parse::<u64>().unwrap_or(0));
    let number = (0..3).fold(0, |n, _| (n << 16) | parts.next().unwrap_or(0)) << 16;
    WindowsResource::new()
        .set("ProductName", "Terrarium")
        .set("FileDescription", "Terrarium harness")
        .set("LegalCopyright", "MIT License")
        .set("FileVersion", &version)
        .set("ProductVersion", &version)
        .set_version_info(VersionInfo::FILEVERSION, number)
        .set_version_info(VersionInfo::PRODUCTVERSION, number)
        .compile_for("terrarium-harness")
        .expect("버전 정보");
}
