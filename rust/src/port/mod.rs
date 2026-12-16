//! 하네스 모듈의 Rust 이식(docs/plan-rust-port.md). Node 원본과 함수 코퍼스(scripts/parity/data/fn-corpus.jsonl)로 대조한다.
pub mod config;
pub mod decision;
pub mod env_file;
pub mod exec;
pub mod github_flow;
pub mod handoff;
pub mod issue_body;
pub mod protocol;
pub mod report;
pub mod sys;
pub mod worker_env;
pub mod worker_slots;
