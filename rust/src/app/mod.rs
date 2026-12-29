//! 데스크톱 앱의 본체 로직. 창·웹뷰·의사 터미널은 rust/shell에 있고, 여기는 그것들 없이 대조할 수 있는 부분이다.
#[cfg(test)]
pub(crate) mod testing;

pub mod accounts;
pub mod flow;
pub mod models;
pub mod prepare;
pub mod projects;
pub mod reports;
pub mod services;
pub mod status;
pub mod ui;
pub mod updater;
