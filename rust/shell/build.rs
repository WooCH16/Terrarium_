// 실행 파일에 적는 것: 공용 컨트롤 6(단추 이름을 정하는 대화상자)과 화면 배율 인식(매니페스트), 아이콘, 버전 정보.
// 버전은 app/package.json 하나에서 읽는다(릴리스 때 올리는 곳). GNU 도구(windres, ar)만으로 된다.
use embed_manifest::{embed_manifest, new_manifest};
use winresource::{VersionInfo, WindowsResource};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../app/package.json");
    println!("cargo:rerun-if-changed=../../app/assets/icon.ico");
    println!("cargo:rerun-if-env-changed=TERRARIUM_SENTRY_DSN");
    // 틀린 주소로 만들면 조용히 아무것도 보내지 않는다. 그래서 여기서 멈춘다(값은 찍지 않는다).
    let dsn = std::env::var("TERRARIUM_SENTRY_DSN").unwrap_or_default();
    let parts = dsn.strip_prefix("https://").and_then(|r| r.split_once('@')).and_then(|(key, rest)| Some((key, rest.rsplit_once('/')?.1)));
    let good = |s: &str, f: fn(&char) -> bool| !s.is_empty() && s.chars().all(|c| f(&c));
    if !dsn.is_empty() && !parts.is_some_and(|(key, project)| good(key, char::is_ascii_alphanumeric) && good(project, char::is_ascii_digit)) {
        panic!("TERRARIUM_SENTRY_DSN이 Sentry의 DSN 모양(https://<키>@<호스트>/<프로젝트 번호>)이 아닙니다");
    }
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    embed_manifest(new_manifest("Terrarium")).expect("매니페스트");
    let text = std::fs::read_to_string("../../app/package.json").expect("app/package.json");
    let version = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|p| p["version"].as_str().map(str::to_string)).expect("version");
    let mut parts = version.split(['.', '-', '+']).map(|n| n.parse::<u64>().unwrap_or(0));
    let number = (0..3).fold(0, |n, _| (n << 16) | parts.next().unwrap_or(0)) << 16;
    WindowsResource::new()
        .set_icon("../../app/assets/icon.ico")
        .set("ProductName", "Terrarium")
        .set("FileDescription", "Terrarium")
        .set("LegalCopyright", "MIT License")
        .set("FileVersion", &version)
        .set("ProductVersion", &version)
        .set_version_info(VersionInfo::FILEVERSION, number)
        .set_version_info(VersionInfo::PRODUCTVERSION, number)
        .compile()
        .expect("아이콘과 버전 정보");
}
