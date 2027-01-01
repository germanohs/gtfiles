//! Testes de integração: o programa pela API pública, com arquivos de verdade em pastas
//! temporárias. Um módulo por assunto, em um só executável.
//!
//! Fora daqui ficam o teste que precisa de um processo próprio (`i18n`, pelo idioma global) e as
//! medições feitas à mão (`bench_*`).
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
mod links;
mod moves;
mod network;
mod permissions;
mod queries;
mod races;
mod results;
mod search;
mod search_equivalence;
mod settings;
mod sparse;
mod storage;
mod transfers;
mod undo;
