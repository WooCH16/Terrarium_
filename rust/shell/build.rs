// 공용 컨트롤 6(단추 이름을 정하는 대화상자)과 화면 배율 인식을 실행 파일에 적는다. GNU 도구만으로 된다.
use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest(new_manifest("Terrarium")).expect("매니페스트");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
