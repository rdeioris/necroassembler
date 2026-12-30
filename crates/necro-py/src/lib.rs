//! Native module behind the `necroassembler` Python package. The friendly API lives in
//! `python/necroassembler/__init__.py`.

use std::collections::HashMap;

use necroassembler::source::{FileProvider, MemoryFs, StdFs};
use necroassembler::{assembler_for, Diagnostic, Severity};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList};

fn diag_dict<'py>(py: Python<'py>, d: &Diagnostic, files: &[String]) -> PyResult<Bound<'py, PyDict>> {
    let o = PyDict::new(py);
    o.set_item("severity", if d.severity == Severity::Error { "error" } else { "warning" })?;
    o.set_item("file", files.get(d.span.file as usize).cloned().unwrap_or_default())?;
    o.set_item("line", d.span.line)?;
    o.set_item("column", d.span.col)?;
    o.set_item("length", d.span.len)?;
    o.set_item("message", &d.message)?;
    o.set_item("text", d.render(files))?;
    Ok(o)
}

/// Assembles `source` for `target`. Returns a dict with `ok`; on success also `bytes`,
/// `symbols`, `listing` and `warnings`, on failure `diagnostics`.
///
/// Files for `.include`/`.incbin` come from `files` (name -> bytes) when given, otherwise from
/// the filesystem (relative to `filename`, then `include_paths`).
#[pyfunction]
#[pyo3(signature = (source, target, files=None, filename="<input>", defines=None, include_paths=None))]
fn assemble<'py>(
    py: Python<'py>,
    source: &str,
    target: &str,
    files: Option<HashMap<String, Vec<u8>>>,
    filename: &str,
    defines: Option<HashMap<String, i64>>,
    include_paths: Option<Vec<String>>,
) -> PyResult<Bound<'py, PyDict>> {
    let mem;
    let std_fs;
    let fs: &dyn FileProvider = match files {
        Some(f) => {
            mem = MemoryFs { files: f };
            &mem
        }
        None => {
            std_fs = StdFs { include_paths: include_paths.unwrap_or_default().into_iter().map(Into::into).collect() };
            &std_fs
        }
    };
    let Some(mut asm) = assembler_for(target, fs) else {
        return Err(pyo3::exceptions::PyValueError::new_err(format!("unknown target '{}'", target)));
    };
    if let Some(d) = defines {
        asm.defines = d.into_iter().collect();
    }
    let result = asm.assemble_source(filename, source);
    let out = PyDict::new(py);
    match result {
        Ok(o) => {
            out.set_item("ok", true)?;
            out.set_item("bytes", PyBytes::new(py, &o.bytes))?;
            // what the listing's offsets are into, where the file holds the bytes in another order (neogeo)
            if let Some(image) = &o.image {
                out.set_item("image", PyBytes::new(py, image))?;
            }
            let syms = PyDict::new(py);
            for (k, v) in &o.symbols {
                syms.set_item(k, v)?;
            }
            out.set_item("symbols", syms)?;
            let listing = PyList::empty(py);
            for l in &o.listing {
                let file = o.files.get(l.span.file as usize).cloned().unwrap_or_default();
                listing.append((file, l.span.line, l.address, l.offset, l.len))?;
            }
            out.set_item("listing", listing)?;
            let warnings = PyList::empty(py);
            for w in &o.warnings {
                warnings.append(diag_dict(py, w, &o.files)?)?;
            }
            out.set_item("warnings", warnings)?;
        }
        Err(f) => {
            out.set_item("ok", false)?;
            let diags = PyList::empty(py);
            for d in &f.diagnostics {
                diags.append(diag_dict(py, d, &f.files)?)?;
            }
            out.set_item("diagnostics", diags)?;
        }
    }
    Ok(out)
}

/// `[(name, description, is_platform), ...]`
#[pyfunction]
fn targets() -> Vec<(String, String, bool)> {
    necroassembler::targets().into_iter().map(|t| (t.name.to_string(), t.description.to_string(), t.is_platform)).collect()
}

/// Mnemonics known by a CPU or platform target.
#[pyfunction]
fn mnemonics(target: &str) -> PyResult<Vec<String>> {
    let cpu = necroassembler::platform::by_name(target)
        .map(|p| p.cpu())
        .or_else(|| necroassembler::cpu::by_name(target))
        .ok_or_else(|| pyo3::exceptions::PyValueError::new_err(format!("unknown target '{}'", target)))?;
    Ok(cpu.mnemonics().into_iter().map(String::from).collect())
}

#[pymodule]
fn _necro(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(assemble, m)?)?;
    m.add_function(wrap_pyfunction!(targets, m)?)?;
    m.add_function(wrap_pyfunction!(mnemonics, m)?)?;
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    Ok(())
}
