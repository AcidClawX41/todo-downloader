use super::Entrada;
use std::io::{Read, Seek};
use std::sync::atomic::{AtomicBool, AtomicU64};
// Provisional: el de verdad se está escribiendo aparte.
#[allow(dead_code)]
pub fn leer<R: Read + Seek>(_d: &mut R, _p: &AtomicBool, _a: &AtomicU64) -> anyhow::Result<Vec<Entrada>> {
    anyhow::bail!("todavía no")
}
