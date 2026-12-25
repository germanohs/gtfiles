//! Operações como administrador: o próprio programa é reexecutado pelo UAC.
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;
use windows_sys::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

use crate::core::file_snapshot::CopyConflictMode;
use crate::platform::files::{deletion_paths, transfer_paths};
use crate::platform::windows::fs_ops::to_wide_null;

pub fn elevation_label() -> &'static str {
    t!("Administrador (UAC)", "Administrator (UAC)")
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ElevatedJobSpec {
    pub action: String,
    pub sources: Vec<PathBuf>,
    pub dest_dir: Option<PathBuf>,
    pub replace: bool,
}

fn run_uac_helper(spec: &ElevatedJobSpec, op_label: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| {
        tf!(
            "Não foi possível localizar o executável atual: {e}",
            "Could not locate the current executable: {e}"
        )
    })?;
    let job_path =
        std::env::temp_dir().join(format!("gt-elevated-{}.json", Uuid::new_v4().simple()));
    let json = serde_json::to_string_pretty(spec).map_err(|e| {
        tf!(
            "Falha ao serializar tarefa elevada: {e}",
            "Failed to serialize the elevated job: {e}"
        )
    })?;
    fs::write(&job_path, json).map_err(|e| {
        tf!(
            "Falha ao gravar tarefa elevada temporária: {e}",
            "Failed to write the temporary elevated job: {e}"
        )
    })?;

    let verb = to_wide_null(OsStr::new("runas"));
    let file_w = to_wide_null(exe.as_os_str());
    let params_str = format!("--elevated-job \"{}\"", job_path.display());
    let params_w = to_wide_null(OsStr::new(&params_str));

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: 0x0000_0040, // SEE_MASK_NOCLOSEPROCESS
        lpVerb: verb.as_ptr(),
        lpFile: file_w.as_ptr(),
        lpParameters: params_w.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };

    // SAFETY: os textos de `sei` terminam em NUL e vivem até o fim da chamada.
    let ok = unsafe { ShellExecuteExW(&mut sei) };
    if ok == 0 {
        let _ = fs::remove_file(&job_path);
        return Err(tf!(
            "Autenticação de Administrador (UAC) cancelada ou recusada ao {op_label}.",
            "Administrator authentication (UAC) canceled or refused when trying to {op_label}."
        ));
    }

    if !sei.hProcess.is_null() {
        // SAFETY: o identificador do processo é deste programa e só é fechado depois da espera.
        unsafe {
            windows_sys::Win32::System::Threading::WaitForSingleObject(
                sei.hProcess,
                windows_sys::Win32::System::Threading::INFINITE,
            );
            let mut code = 0u32;
            windows_sys::Win32::System::Threading::GetExitCodeProcess(sei.hProcess, &mut code);
            windows_sys::Win32::Foundation::CloseHandle(sei.hProcess);
            let _ = fs::remove_file(&job_path);
            if code != 0 {
                return Err(tf!(
                    "Falha ao executar {op_label} como Administrador (código {code}).",
                    "Failed to {op_label} as Administrator (code {code})."
                ));
            }
        }
    } else {
        let _ = fs::remove_file(&job_path);
    }
    Ok(())
}

pub fn run_root_copy(
    sources: &[PathBuf],
    dest_dir: &Path,
    conflict_mode: CopyConflictMode,
) -> Result<(), String> {
    let (sources, dest) = transfer_paths(sources, dest_dir, false)?;
    let spec = ElevatedJobSpec {
        action: "copy".to_string(),
        sources,
        dest_dir: Some(dest),
        replace: conflict_mode == CopyConflictMode::Replace,
    };
    run_uac_helper(&spec, t!("copiar arquivos", "copy files"))
}

pub fn run_root_delete(paths: &[PathBuf]) -> Result<(), String> {
    let spec = ElevatedJobSpec {
        action: "delete".to_string(),
        sources: deletion_paths(paths)?,
        dest_dir: None,
        replace: false,
    };
    run_uac_helper(&spec, t!("excluir arquivos", "delete files"))
}

pub fn run_root_move(
    _sources: &[std::path::PathBuf],
    _dest_dir: &std::path::Path,
    _conflict_mode: crate::core::file_snapshot::CopyConflictMode,
) -> Result<(), String> {
    Err(t!(
        "Mover como administrador não está disponível nesta plataforma.",
        "Move as administrator is not available on this platform."
    )
    .to_string())
}

/// Se o programa foi aberto como administrador para cumprir uma tarefa (`--elevated-job
/// <arquivo>`), cumpre e devolve o código de saída; senão, `None` e o programa abre normalmente.
pub fn run_elevated_job_if_asked() -> Option<i32> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--elevated-job"
            && let Some(job_file) = args.next()
        {
            let Ok(raw) = fs::read_to_string(&job_file) else {
                return Some(2);
            };
            let Ok(spec) = serde_json::from_str::<ElevatedJobSpec>(&raw) else {
                return Some(3);
            };
            let cancel = crate::core::operation_progress::CancelToken::new();
            let res = match spec.action.as_str() {
                "copy" => {
                    let Some(dest) = spec.dest_dir else {
                        return Some(4);
                    };
                    let mode = if spec.replace {
                        CopyConflictMode::Replace
                    } else {
                        CopyConflictMode::Rename
                    };
                    crate::app::file_operations::FileOperationService::copy(
                        &spec.sources,
                        &dest,
                        32,
                        8,
                        cancel,
                        1,
                        mode,
                        None::<fn(crate::core::operation_progress::OperationProgress)>,
                    )
                }
                "delete" => crate::app::file_operations::FileOperationService::delete(
                    &spec.sources,
                    32,
                    8,
                    cancel,
                    1,
                    None::<fn(crate::core::operation_progress::OperationProgress)>,
                ),
                _ => return Some(5),
            };
            return Some(if res.errors.is_empty() && !res.cancelled {
                0
            } else {
                1
            });
        }
    }
    None
}
