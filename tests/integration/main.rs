//! Testes de integração: o programa pela API pública, com arquivos de verdade em pastas
//! temporárias. Um módulo por assunto, em um só executável.
//!
//! Fora daqui ficam os testes que precisam de um processo próprio (`i18n`, pelo idioma global, e
//! `drive_local`, pelo ambiente) e as medições feitas à mão (`bench_*`).
mod common;

mod archives;
mod controller;
mod copy;
mod delete;
mod documents;
mod elevation;
mod encodings;
mod find_text;
mod folders;
mod moves;
mod network;
mod queries;
mod races;
mod results;
mod search;
mod search_equivalence;
mod settings;
mod storage;
mod transfers;
mod undo;
