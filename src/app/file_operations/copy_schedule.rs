//! Organização e escalonamento da fila de cópia por banda × tamanho × IOPS e topologia do disco.
//!
//! Em vez de uma fila única que serializa fases (primeiro todos os arquivos grandes, depois todos
//! os pequenos com baixa utilização do barramento), os itens são classificados em camadas físicas:
//! - **Banda (Grandes ≥ 16 MiB)**: ordenados do maior para o menor (LPT) para evitar cauda ociosa,
//!   com faixas paralelas ou pipeline dedicado quando há um arquivo dominante.
//! - **Equilibrados (128 KiB .. 16 MiB)**: agrupados por pasta em ordem de inode.
//! - **IOPS (Pequenos ≤ 128 KiB)**: blocos por pasta. No ext4, também mantemos os
//!   arquivos a substituir junto dos novos, sem mudar a forma de publicação de cada um.
//!
//! Em SSD/NVMe locais com carga mista, as pistas de Banda e de IOPS rodam **simultaneamente**
//! com roubo dinâmico de trabalho; em HDD/USB o motor serializa em ordem de inode para evitar
//! *seeks*; em volumes Btrfs/XFS locais prioriza clonagem instantânea (`FICLONE`).
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::Path;

use super::PlannedFile;
use super::small_pipeline::{SLAB_CAPACITY, SmallChunk, build_small_chunks};
use crate::platform::linux::storage_topology::{CopyTopology, FsKind};

/// Trabalho aproximado para abrir, criar e publicar um arquivo, inclusive se vazio.
const PER_FILE: u64 = 32 << 10;
/// Acima deste tamanho o custo é dominado pela banda sequencial do barramento.
pub(super) const LARGE_TIER_MIN: u64 = 16 << 20;
/// Até este tamanho o custo é dominado por latência de metadados e IOPS.
pub(super) const SMALL_TIER_MAX: u64 = 128 << 10;
/// Mínimo de arquivos pequenos para compensar o pipeline dedicado de leitores/escritores.
const SMALL_PIPELINE_MIN_FILES: usize = 128;
/// Só o volume da fila de pequenos decide se vale priorizar os lotes mais pesados.
const BULK_SMALL_BYTES: u128 = 1 << 30;
/// Limite de arquivos e carga útil por bloco do pipeline de pequenos:
/// - Desacoplado (Btrfs): 256 KiB cabe no cache L2 dos P-cores.
/// - Acoplado (ext4/XFS/F2FS): até 64 arquivos por abertura da pasta de origem.
const SMALL_CHUNK_MAX_FILES: usize = 64;
const SMALL_CHUNK_MAX_PAYLOAD: usize = SLAB_CAPACITY;
const COUPLED_CHUNK_MAX_FILES: usize = 64;
/// Mínimo de bytes em um arquivo grande dominante para ativar faixas paralelas.
const STRIPED_HUGE_MIN: u64 = 64 << 20;
/// Limiar para habilitar afinidade aos núcleos de desempenho em transferências locais.
const AFFINITY_MIN_BYTES: u64 = 32 << 20;
const AFFINITY_MIN_SMALL_FILES: usize = 1_024;

pub(super) enum ScheduleMode<'a> {
    /// Fila plana (serial, reflink local, HDD/USB ordenado, rede/FUSE ou lote pequeno).
    Flat {
        files: Vec<&'a PlannedFile>,
        batch: usize,
        workers: usize,
        stripe_workers: usize,
        parallel_single: bool,
    },
    /// Lote puramente de arquivos pequenos (com eventuais médios drenados ao fim pelos escritores).
    /// `decoupled = true` no Btrfs (desacopla leitura NVMe do limite de 4 escritores);
    /// `decoupled = false` em ext4/XFS/F2FS (executores acoplados L1-hot com janela `WILLNEED`).
    SmallPool {
        chunks: Vec<SmallChunk<'a>>,
        medium: Vec<&'a PlannedFile>,
        read_workers: usize,
        write_workers: usize,
        decoupled: bool,
    },
    /// Transferência orientada a banda (arquivos grandes e/ou médios em SSD/NVMe).
    BandwidthPool {
        large: Vec<&'a PlannedFile>,
        medium: Vec<&'a PlannedFile>,
        workers: usize,
        dominant_stripes: usize,
        dominant_parallel: bool,
    },
    /// Carga mista entre discos distintos: pista de Banda e pista de IOPS rodam juntas com
    /// roubo dinâmico dos médios/restantes.
    CoScheduled {
        large: Vec<&'a PlannedFile>,
        medium: Vec<&'a PlannedFile>,
        small_chunks: Vec<SmallChunk<'a>>,
        bw_workers: usize,
        dominant_stripes: usize,
        dominant_parallel: bool,
        sm_read_workers: usize,
        sm_write_workers: usize,
        sm_decoupled: bool,
    },
    /// Carga mista no mesmo disco físico (ex.: ext4 → ext4): executa a pista de banda e logo em
    /// seguida o pool de pequenos, evitando disputa de journal JBD2 e fragmentação.
    PhasedBandwidthThenSmall {
        large: Vec<&'a PlannedFile>,
        medium: Vec<&'a PlannedFile>,
        small_chunks: Vec<SmallChunk<'a>>,
        bw_workers: usize,
        dominant_stripes: usize,
        dominant_parallel: bool,
        sm_read_workers: usize,
        sm_write_workers: usize,
        sm_decoupled: bool,
    },
}

pub(super) struct CopySchedule<'a> {
    pub(super) mode: ScheduleMode<'a>,
    /// Número efetivo de executores exibido no painel de progresso (sempre `<= budget`).
    pub(super) reported_workers: usize,
    pub(super) prefer_performance: bool,
    pub(super) topology: Option<CopyTopology>,
}

impl<'a> CopySchedule<'a> {
    pub(super) fn new(
        files: &'a [PlannedFile],
        budget: usize,
        scanners_budget: usize,
        topology: Option<CopyTopology>,
    ) -> Self {
        if files.is_empty() {
            return Self {
                mode: ScheduleMode::Flat {
                    files: Vec::new(),
                    batch: 1,
                    workers: 0,
                    stripe_workers: 1,
                    parallel_single: false,
                },
                reported_workers: 0,
                prefer_performance: false,
                topology,
            };
        }

        let budget = budget.max(1);
        let scanners_budget = scanners_budget.max(1);
        let all_same_src_dev = {
            let dev = files[0].snapshot.dev;
            files.iter().all(|f| f.snapshot.dev == dev)
        };
        // Só usa a topologia pré-sondada se todas as origens pertencem ao mesmo volume.
        let topo = topology.filter(|_| all_same_src_dev);
        let total_bytes: u128 = files.iter().map(|f| u128::from(f.snapshot.len)).sum();

        // Caso serial explícito (`budget == 1`): preserva a ordem do inventário sem threads extras.
        if budget == 1 {
            return Self {
                mode: ScheduleMode::Flat {
                    files: files.iter().collect(),
                    batch: 1,
                    workers: 1,
                    stripe_workers: 1,
                    parallel_single: false,
                },
                reported_workers: 1,
                prefer_performance: false,
                topology: topo,
            };
        }

        // Caso 1: mesmo sistema de arquivos com reflink (Btrfs/XFS/bcachefs).
        if let Some(t) = topo
            && t.reflink_possible
        {
            return Self::schedule_reflink(files, budget, t);
        }

        // Caso 2: disco mecânico (HDD) ou mídia removível USB — evita seeks e thrashing.
        if let Some(t) = topo
            && (t.is_rotational() || t.is_usb())
        {
            return Self::schedule_ordered_media(files, budget, t);
        }

        // Caso 3: rede / FUSE ou topologia desconhecida — fila plana LPT + pastas agrupadas.
        let Some(t) = topo.filter(CopyTopology::is_local_fast) else {
            return Self::schedule_network_or_generic(files, budget, topo);
        };

        // Caso 4: sistemas locais rápidos (NVMe / SSD / tmpfs) sem reflink.
        Self::schedule_fast_local(files, budget, scanners_budget, total_bytes, t)
    }

    fn schedule_reflink(files: &'a [PlannedFile], budget: usize, topo: CopyTopology) -> Self {
        let is_btrfs = topo.is_btrfs_dst();
        // No Btrfs a criação de metadados é o gargalo, sobretudo com reflink local.
        let cap = if is_btrfs {
            budget.min(4)
        } else {
            budget.min(8)
        };
        let workers = cap.max(1).min(files.len());
        let mut refs: Vec<&'a PlannedFile> = files.iter().collect();
        // Se o destino tiver `chattr +C` (sem reflink), os arquivos grandes ainda começam antes.
        let total_bytes: u128 = files.iter().map(|f| u128::from(f.snapshot.len)).sum();
        let cutoff = priority_cutoff(total_bytes, files.len(), workers);
        let largest = files.iter().map(|f| f.snapshot.len).max().unwrap_or(0);
        if workers > 1 && largest >= cutoff {
            refs.sort_by_key(|f| {
                Reverse(if f.snapshot.len >= cutoff {
                    f.snapshot.len
                } else {
                    0
                })
            });
        }
        let prefer_performance = is_btrfs && files.len() >= 4_096 && workers > 1;
        Self {
            mode: ScheduleMode::Flat {
                files: refs,
                batch: 1,
                workers,
                stripe_workers: 1,
                parallel_single: false,
            },
            reported_workers: workers,
            prefer_performance,
            topology: Some(topo),
        }
    }

    /// Em HDD e USB, misturar leitura aleatória de pequenos com fluxo sequencial de grandes destrói
    /// a taxa do barramento por causa de *seeks* ou sobrecarga do controlador USB.
    fn schedule_ordered_media(files: &'a [PlannedFile], budget: usize, topo: CopyTopology) -> Self {
        let max_w = if topo.is_rotational() {
            if topo.same_physical_disk { 1 } else { 2 }
        } else {
            2
        };
        let workers = budget.min(max_w).max(1).min(files.len());
        let mut refs: Vec<&'a PlannedFile> = files.iter().collect();
        // Ordenação por pasta e inode na origem mantém o cabeçote em varredura contígua.
        refs.sort_by(|a, b| {
            a.snapshot
                .dev
                .cmp(&b.snapshot.dev)
                .then_with(|| a.source.parent().cmp(&b.source.parent()))
                .then_with(|| a.snapshot.ino.cmp(&b.snapshot.ino))
        });
        Self {
            mode: ScheduleMode::Flat {
                files: refs,
                batch: if workers == 1 { 1 } else { 16 },
                workers,
                stripe_workers: 1,
                parallel_single: false,
            },
            reported_workers: workers,
            prefer_performance: false,
            topology: Some(topo),
        }
    }

    fn schedule_network_or_generic(
        files: &'a [PlannedFile],
        budget: usize,
        topo: Option<CopyTopology>,
    ) -> Self {
        let is_btrfs_dst = topo.is_some_and(|t| t.is_btrfs_dst());
        let cap = if is_btrfs_dst { budget.min(8) } else { budget };
        let workers = cap.max(1).min(files.len());
        let mut refs = order_folder_coherent(files.iter().collect());
        let total_bytes: u128 = files.iter().map(|f| u128::from(f.snapshot.len)).sum();
        let cutoff = priority_cutoff(total_bytes, files.len(), workers);
        let largest = files.iter().map(|f| f.snapshot.len).max().unwrap_or(0);
        if workers > 1 && largest >= cutoff {
            refs.sort_by_key(|f| {
                Reverse(if f.snapshot.len >= cutoff {
                    f.snapshot.len
                } else {
                    0
                })
            });
        }
        Self {
            mode: ScheduleMode::Flat {
                files: refs,
                batch: 1,
                workers,
                stripe_workers: 1,
                parallel_single: files.len() == 1 && budget > 1,
            },
            reported_workers: workers,
            prefer_performance: false,
            topology: topo,
        }
    }

    fn schedule_fast_local(
        files: &'a [PlannedFile],
        budget: usize,
        scanners_budget: usize,
        total_bytes: u128,
        topo: CopyTopology,
    ) -> Self {
        let cpus = crate::core::parallel::available_threads();
        let one_folder = {
            let first = target_parent(&files[0]);
            files.iter().all(|f| target_parent(f) == first)
        };
        let btrfs_dst = topo.is_btrfs_dst();
        let effective_budget = local_worker_cap(files, budget, btrfs_dst, one_folder, cpus);
        let prefer_performance = total_bytes >= u128::from(AFFINITY_MIN_BYTES)
            || files.len() >= AFFINITY_MIN_SMALL_FILES;

        // Arquivo único: caminho direto de alta banda (faixas paralelas ou FastStream/Btrfs).
        if files.len() == 1 {
            let len = files[0].snapshot.len;
            let stripe_workers = if topo.prefers_striped_huge_file() && len >= STRIPED_HUGE_MIN {
                budget.min(4)
            } else {
                1
            };
            return Self {
                mode: ScheduleMode::Flat {
                    files: vec![&files[0]],
                    batch: 1,
                    workers: 1,
                    stripe_workers,
                    parallel_single: stripe_workers == 1 && budget > 1,
                },
                reported_workers: 1,
                prefer_performance: len >= AFFINITY_MIN_BYTES,
                topology: Some(topo),
            };
        }

        // O destino ext4 pode processar as substituições no próprio executor da pasta.
        let ext4 = topo.dst.fs == FsKind::Ext4;
        let mut large: Vec<&'a PlannedFile> = Vec::new();
        let mut medium_raw: Vec<&'a PlannedFile> = Vec::new();
        let mut small_raw: Vec<&'a PlannedFile> = Vec::new();
        let mut large_bytes: u128 = 0;
        let mut medium_bytes: u128 = 0;

        for file in files {
            let len = file.snapshot.len;
            if len >= LARGE_TIER_MIN {
                large.push(file);
                large_bytes += u128::from(len);
            } else if len <= SMALL_TIER_MAX && (file.existing_target.is_none() || ext4) {
                small_raw.push(file);
            } else {
                medium_raw.push(file);
                medium_bytes += u128::from(len);
            }
        }

        // LPT (maiores primeiro) na camada de banda para iniciar a cauda pesada em t = 0.
        large.sort_by_key(|f| Reverse(f.snapshot.len));
        let medium = order_folder_coherent(medium_raw);

        let use_small_pipeline =
            small_raw.len() >= SMALL_PIPELINE_MIN_FILES && effective_budget >= 2;
        // No Btrfs com orçamento amplo (> 4), desacoplar leitores dos 4 escritores evita
        // estrangular a leitura no NVMe. Em perfis conservadores (ex.: Maquina DEV, budget <= 4)
        // e em ext4/XFS/F2FS, executores acoplados L1-hot com fronteira `WILLNEED` entregam alta
        // vazão sem criar threads extras de leitura nem copiar slabs entre núcleos.
        let sm_decoupled = btrfs_dst && effective_budget > 4;

        let small_batches = |files| {
            if ext4 && topo.is_btrfs_src() {
                let small_bytes = total_bytes - large_bytes - medium_bytes;
                scan_order_chunks(files, small_bytes >= BULK_SMALL_BYTES)
            } else if sm_decoupled {
                build_small_chunks(files, SMALL_CHUNK_MAX_FILES, SMALL_CHUNK_MAX_PAYLOAD)
            } else {
                build_small_chunks(files, COUPLED_CHUNK_MAX_FILES, usize::MAX)
            }
        };

        // 1. Lote puramente pequeno (ou pequenos + poucos médios leves) -> pool de IOPS.
        if use_small_pipeline && large.is_empty() && medium_bytes < u128::from(AFFINITY_MIN_BYTES) {
            // Cada substituição passa também pela revalidação e pela troca atômica.
            // Em pastas independentes, preserve a concorrência da fila de substituições.
            let replacing =
                ext4 && !one_folder && small_raw.iter().all(|f| f.existing_target.is_some());
            let chunks = small_batches(small_raw);
            let write_workers = if replacing {
                effective_budget.min(32)
            } else {
                small_writer_count(effective_budget, btrfs_dst, one_folder)
            }
            .min(chunks.len());
            let read_workers =
                small_reader_count(effective_budget, scanners_budget, write_workers, topo);
            let reported = write_workers.clamp(1, budget.min(files.len()));
            return Self {
                mode: ScheduleMode::SmallPool {
                    chunks,
                    medium,
                    read_workers,
                    write_workers,
                    decoupled: sm_decoupled,
                },
                reported_workers: reported,
                prefer_performance,
                topology: Some(topo),
            };
        }

        // 2. Carga mista (Banda + IOPS juntos).
        if use_small_pipeline
            && (!large.is_empty() || medium_bytes >= u128::from(AFFINITY_MIN_BYTES))
        {
            let chunks = small_batches(small_raw);
            // Entre discos distintos, as pistas de Banda e IOPS rodam juntas!
            // No mesmo disco físico (ex.: ext4 → ext4), duas fases especializadas (Banda → IOPS)
            // evitam a disputa do journal JBD2 e preservam a velocidade de sincronização.
            let allow_concurrent_lanes = !topo.same_physical_disk;

            if allow_concurrent_lanes {
                let bw_target = if large.is_empty() {
                    medium.len().min(4)
                } else {
                    large.len().min(4)
                };
                let max_bw = if effective_budget <= 2 {
                    1
                } else {
                    effective_budget.saturating_sub(1).min(4)
                };
                let bw_workers = bw_target.clamp(1, max_bw);
                let (dominant_stripes, dominant_parallel) =
                    dominant_boost(&large, large_bytes, budget, bw_workers, topo);
                let sm_budget_rem = effective_budget.saturating_sub(bw_workers).max(1);
                let sm_write_workers = if btrfs_dst {
                    sm_budget_rem.min(3)
                } else {
                    sm_budget_rem.min(if one_folder { 6 } else { 8 })
                }
                .min(chunks.len());
                let sm_read_workers = small_reader_count_cosched(
                    effective_budget,
                    scanners_budget,
                    sm_write_workers,
                    topo,
                );
                let reported = (bw_workers + sm_write_workers).clamp(1, budget.min(files.len()));
                return Self {
                    mode: ScheduleMode::CoScheduled {
                        large,
                        medium,
                        small_chunks: chunks,
                        bw_workers,
                        dominant_stripes,
                        dominant_parallel,
                        sm_read_workers,
                        sm_write_workers,
                        sm_decoupled,
                    },
                    reported_workers: reported,
                    prefer_performance: true,
                    topology: Some(topo),
                };
            }

            let bw_workers = if large.is_empty() {
                effective_budget.min(medium.len()).max(1)
            } else {
                effective_budget.min(large.len() + medium.len()).clamp(1, 8)
            };
            let (dominant_stripes, dominant_parallel) =
                dominant_boost(&large, large_bytes, budget, bw_workers, topo);
            let sm_write_workers =
                small_writer_count(effective_budget, btrfs_dst, one_folder).min(chunks.len());
            let sm_read_workers =
                small_reader_count(effective_budget, scanners_budget, sm_write_workers, topo);
            let reported = bw_workers
                .max(sm_write_workers)
                .clamp(1, budget.min(files.len()));
            return Self {
                mode: ScheduleMode::PhasedBandwidthThenSmall {
                    large,
                    medium,
                    small_chunks: chunks,
                    bw_workers,
                    dominant_stripes,
                    dominant_parallel,
                    sm_read_workers,
                    sm_write_workers,
                    sm_decoupled,
                },
                reported_workers: reported,
                prefer_performance: true,
                topology: Some(topo),
            };
        }

        // 3. Sem pipeline de pequenos: junte pequenos residuais aos médios em blocos coerentes por pasta.
        let mut combined_medium = medium;
        if !small_raw.is_empty() {
            combined_medium.extend(order_folder_coherent(small_raw));
        }

        if !large.is_empty() {
            let workers = effective_budget.clamp(1, files.len());
            let (dominant_stripes, dominant_parallel) =
                dominant_boost(&large, large_bytes, budget, workers, topo);
            return Self {
                mode: ScheduleMode::BandwidthPool {
                    large,
                    medium: combined_medium,
                    workers,
                    dominant_stripes,
                    dominant_parallel,
                },
                reported_workers: workers,
                prefer_performance: prefer_performance && workers > 1 || dominant_stripes > 1,
                topology: Some(topo),
            };
        }

        // 4. Lote curto/médio (< 128 pequenos, nenhum grande): fila plana coerente por pasta.
        let workers = effective_budget.clamp(1, files.len());
        Self {
            mode: ScheduleMode::Flat {
                files: combined_medium,
                batch: if workers > 1 && files.len() >= 64 {
                    8
                } else {
                    1
                },
                workers,
                stripe_workers: 1,
                parallel_single: false,
            },
            reported_workers: workers,
            prefer_performance: prefer_performance && workers > 1,
            topology: Some(topo),
        }
    }
}

/// Calcula se o primeiro arquivo grande domina o lote (ex.: arquivo único gigante ou *straggler*)
/// e retorna `(stripe_workers, parallel_single)` adequados à topologia.
fn dominant_boost(
    large: &[&PlannedFile],
    large_bytes: u128,
    budget: usize,
    bw_workers: usize,
    topo: CopyTopology,
) -> (usize, bool) {
    let Some(first) = large.first() else {
        return (1, false);
    };
    if budget <= 1 {
        return (1, false);
    }
    let len = first.snapshot.len;
    let is_single_large = large.len() == 1;
    let dominates_tail = len >= 128 << 20 && u128::from(len) * 2 >= large_bytes;
    if !is_single_large && !dominates_tail {
        return (1, false);
    }
    if topo.prefers_striped_huge_file() && len >= STRIPED_HUGE_MIN {
        let cap = if is_single_large {
            budget.min(4)
        } else {
            // Com outros arquivos grandes rodando em paralelo, use até 2 faixas no dominante.
            budget
                .saturating_sub(bw_workers.saturating_sub(1))
                .clamp(2, 4)
                .min(2)
        };
        if cap >= 2 {
            return (cap, false);
        }
    }
    (1, true)
}

fn small_writer_count(budget: usize, btrfs_dst: bool, one_folder: bool) -> usize {
    if btrfs_dst {
        budget.clamp(1, 4)
    } else if one_folder {
        budget.clamp(1, 6)
    } else {
        budget.clamp(1, 16)
    }
}

fn small_reader_count(
    budget: usize,
    scanners_budget: usize,
    write_workers: usize,
    topo: CopyTopology,
) -> usize {
    // Em perfis conservadores (ex.: Maquina DEV com budget <= 4), mantém leitura enxuta.
    if budget <= 4 {
        return budget.min(scanners_budget).max(1);
    }
    if topo.is_nvme_src() {
        let target = if topo.is_btrfs_dst() {
            (budget * 2).min(16)
        } else {
            (budget * 2).min(24)
        };
        return target.min(scanners_budget).max(write_workers);
    }
    budget.min(scanners_budget).min(12).max(write_workers)
}

fn small_reader_count_cosched(
    budget: usize,
    scanners_budget: usize,
    sm_write_workers: usize,
    topo: CopyTopology,
) -> usize {
    if budget <= 4 {
        return sm_write_workers.min(scanners_budget).max(1);
    }
    if topo.is_nvme_src() {
        return (sm_write_workers * 2).max(8).min(scanners_budget).min(16);
    }
    (sm_write_workers * 2).min(scanners_budget).clamp(1, 8)
}

/// Limita o pool local de executores evitando criar dezenas de threads em lotes minúsculos
/// e respeitando a disputa de metadados no Btrfs ou em pasta única.
fn local_worker_cap(
    files: &[PlannedFile],
    budget: usize,
    btrfs_dst: bool,
    one_folder: bool,
    cpus: usize,
) -> usize {
    let fs_cap = if btrfs_dst {
        budget.min(8)
    } else if one_folder {
        budget.min(cpus.min(8))
    } else {
        budget.min(cpus * 2)
    };
    const PER_WORKER: u64 = 1 << 20;
    if files.len() >= fs_cap * (PER_WORKER / PER_FILE) as usize {
        return fs_cap.max(1).min(files.len());
    }
    let work: u64 = files
        .iter()
        .map(|f| f.snapshot.len.saturating_add(PER_FILE).min(PER_WORKER))
        .sum();
    (work.div_ceil(PER_WORKER) as usize)
        .clamp(1, fs_cap.max(1))
        .min(files.len())
}

fn priority_cutoff(bytes: u128, count: usize, workers: usize) -> u64 {
    let work = bytes + count as u128 * u128::from(PER_FILE);
    work.div_ceil(workers.max(1) as u128 * 8)
        .clamp(1 << 20, 16 << 20) as u64
}

fn target_parent(file: &PlannedFile) -> Option<&Path> {
    file.target.as_deref().unwrap_or(&file.source).parent()
}

/// Btrfs → ext4. Os filhos de uma pasta já chegam juntos do inventário.
/// Mesmo numa seleção intercalada, um lote nunca mistura dois pares de pastas.
fn scan_order_chunks(files: Vec<&PlannedFile>, by_size: bool) -> Vec<SmallChunk<'_>> {
    let mut batches = Vec::new();
    for run in files.chunk_by(|a, b| {
        a.source.parent().map(Path::as_os_str) == b.source.parent().map(Path::as_os_str)
            && target_parent(a).map(Path::as_os_str) == target_parent(b).map(Path::as_os_str)
    }) {
        for (part, slice) in run.chunks(COUPLED_CHUNK_MAX_FILES).enumerate() {
            batches.push((
                part,
                SmallChunk {
                    files: slice.to_vec(),
                    payload_bytes: slice.iter().map(|f| f.snapshot.len as usize).sum(),
                },
            ));
        }
    }
    // Em árvores volumosas, comece pelos lotes com mais bytes. Nas demais,
    // alterne as pastas. A ordem de leitura dentro de cada lote é preservada.
    if by_size {
        batches.sort_unstable_by_key(|(_, batch)| Reverse(batch.payload_bytes));
    } else {
        batches.sort_by_key(|(part, _)| *part);
    }
    batches.into_iter().map(|(_, batch)| batch).collect()
}

/// Agrupa por pasta de destino, ordena cada pasta por `ino` na origem, fatiando em blocos de
/// 32 itens e intercalando os blocos pelo índice do pedaço: cada executor fica numa pasta
/// diferente (zero disputa de trava) com 100% de aproveitamento do cache de descritor de pasta.
fn order_folder_coherent<'a>(files: Vec<&'a PlannedFile>) -> Vec<&'a PlannedFile> {
    if files.len() <= 1 {
        return files;
    }
    let mut slots: HashMap<Option<&Path>, usize> = HashMap::new();
    let mut groups: Vec<Vec<&'a PlannedFile>> = Vec::new();
    for file in files {
        let slot = *slots.entry(target_parent(file)).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[slot].push(file);
    }
    const BLOCK: usize = 32;
    let mut blocks: Vec<(usize, Vec<&'a PlannedFile>)> = Vec::new();
    for mut group in groups {
        group.sort_unstable_by_key(|f| f.snapshot.ino);
        for (part, slice) in group.chunks(BLOCK).enumerate() {
            blocks.push((part, slice.to_vec()));
        }
    }
    blocks.sort_by_key(|(part, _)| *part);
    let total: usize = blocks.iter().map(|(_, b)| b.len()).sum();
    let mut out = Vec::with_capacity(total);
    for (_, block) in blocks {
        out.extend(block);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::file_snapshot::{CopyConflictMode, FileSnapshot};
    use crate::platform::linux::storage_topology::{FsKind, MediaKind, VolumeTopology};

    fn file(path: &str, dev: u64, ino: u64, len: u64) -> PlannedFile {
        PlannedFile {
            source: path.into(),
            target: Some(format!("dst/{path}").into()),
            snapshot: FileSnapshot {
                dev,
                ino,
                len,
                mtime_sec: 0,
                mtime_nsec: 0,
                atime_sec: 0,
                atime_nsec: 0,
                mode: 0o644,
                read_only: false,
            },
            conflict_mode: CopyConflictMode::Rename,
            existing_target: None,
        }
    }

    fn nvme_topo(src_fs: FsKind, dst_fs: FsKind, same_disk: bool) -> CopyTopology {
        let src = VolumeTopology {
            fs: src_fs,
            media: MediaKind::Nvme,
            st_dev: 1,
            mount_dev: Some((259, 1)),
            disk_id: Some((259, 0)),
        };
        let dst = VolumeTopology {
            fs: dst_fs,
            media: MediaKind::Nvme,
            st_dev: if same_disk && src_fs == dst_fs { 1 } else { 2 },
            mount_dev: if same_disk && src_fs == dst_fs {
                Some((259, 1))
            } else {
                Some((259, 2))
            },
            disk_id: Some((259, u32::from(!same_disk))),
        };
        CopyTopology::from_volumes(src, dst)
    }

    #[test]
    fn mixed_nvme_workload_uses_coscheduled_lanes_with_dominant_boost() {
        let mut files: Vec<PlannedFile> = (0..512)
            .map(|i| file(&format!("d{}/f{i}", i % 16), 1, i as u64, 8 << 10))
            .collect();
        files.push(file("huge.iso", 1, 9999, 1536 << 20));
        let topo = nvme_topo(FsKind::Ext4, FsKind::Btrfs, false);
        let sched = CopySchedule::new(&files, 8, 32, Some(topo));
        assert!(sched.reported_workers <= 8 && sched.reported_workers >= 2);
        match sched.mode {
            ScheduleMode::CoScheduled {
                large,
                small_chunks,
                bw_workers,
                dominant_stripes,
                sm_write_workers,
                sm_read_workers,
                ..
            } => {
                assert_eq!(large.len(), 1);
                assert_eq!(large[0].snapshot.len, 1536 << 20);
                assert!(!small_chunks.is_empty());
                assert_eq!(bw_workers, 1);
                assert_eq!(dominant_stripes, 4);
                assert!(sm_write_workers <= 3);
                assert!(sm_read_workers >= 8);
            }
            _ => panic!("expected CoScheduled mode for straggler workload"),
        }
    }

    #[test]
    fn btrfs_source_single_huge_prefers_single_stream_pipeline_over_stripes() {
        let files = [file("huge.iso", 1, 1, 1536 << 20)];
        let topo = nvme_topo(FsKind::Btrfs, FsKind::Ext4, false);
        let sched = CopySchedule::new(&files, 8, 32, Some(topo));
        match sched.mode {
            ScheduleMode::Flat {
                stripe_workers,
                parallel_single,
                ..
            } => {
                assert_eq!(stripe_workers, 1);
                assert!(parallel_single);
            }
            _ => panic!("expected Flat single-file mode"),
        }
    }

    #[test]
    fn ext4_same_disk_single_huge_enables_striped_copy() {
        let files = [file("huge.iso", 1, 1, 1536 << 20)];
        let topo = nvme_topo(FsKind::Ext4, FsKind::Ext4, true);
        let sched = CopySchedule::new(&files, 8, 32, Some(topo));
        match sched.mode {
            ScheduleMode::Flat {
                stripe_workers,
                parallel_single,
                ..
            } => {
                assert_eq!(stripe_workers, 4);
                assert!(!parallel_single);
            }
            _ => panic!("expected Flat single-file striped mode"),
        }
    }

    #[test]
    fn one_ext4_folder_does_not_use_the_whole_copy_pool() {
        let files: Vec<_> = (0..4096)
            .map(|i| file(&format!("flat/{i}"), 1, i, 4096))
            .collect();
        let topo = nvme_topo(FsKind::Btrfs, FsKind::Ext4, false);
        let schedule = CopySchedule::new(&files, 32, 64, Some(topo));
        assert!((1..=6).contains(&schedule.reported_workers));
    }

    #[test]
    fn small_folder_reports_only_workers_with_a_batch() {
        let files: Vec<_> = (0..128)
            .map(|i| file(&format!("flat/{i}"), 1, i, 4096))
            .collect();
        let topo = nvme_topo(FsKind::Btrfs, FsKind::Ext4, false);
        let schedule = CopySchedule::new(&files, 32, 64, Some(topo));
        // Dois lotes de 64 arquivos. Um sistema com apenas uma CPU usa a fila serial.
        assert_eq!(
            schedule.reported_workers,
            2.min(crate::core::parallel::available_threads())
        );
    }

    #[test]
    fn btrfs_to_ext4_preserves_scan_order_inside_each_small_folder_batch() {
        let mut files: Vec<_> = (0..130)
            .map(|i| file(&format!("tree/{i}"), 1, 200 - i, 4096))
            .collect();
        // Seleção com uma pasta de destino diferente e um nome igual ao da primeira pasta.
        files[128].target = Some("other/0".into());
        files[129].source = "different/0".into();
        let topo = nvme_topo(FsKind::Btrfs, FsKind::Ext4, false);
        let schedule = CopySchedule::new(&files, 8, 32, Some(topo));
        let ScheduleMode::SmallPool { chunks, .. } = schedule.mode else {
            panic!("esperada uma fila de arquivos pequenos");
        };
        let batches: Vec<_> = chunks
            .iter()
            .map(|c| (c.files[0].snapshot.ino, c.files.len()))
            .collect();
        assert_eq!(batches, [(200, 64), (72, 1), (71, 1), (136, 64)]);
        for chunk in chunks {
            assert_eq!(chunk.payload_bytes, 4096 * chunk.files.len());
            assert!(
                chunk
                    .files
                    .windows(2)
                    .all(|w| w[0].snapshot.ino == w[1].snapshot.ino + 1)
            );
        }
    }

    #[test]
    fn bulk_copy_prioritizes_heavy_batches_without_reordering_their_files() {
        // Apenas metadados. Mais de 1 GiB de arquivos pequenos, parte já no destino.
        const COUNT: u64 = 12 * 1024;
        let mut files: Vec<_> = (0..COUNT)
            .map(|i| {
                let mut f = file(&format!("folder-{}/f{i}", i / 32), 1, i, (80 << 10) + i * 2);
                f.conflict_mode = CopyConflictMode::Replace;
                if i % 4 != 0 {
                    f.existing_target = Some(FileSnapshot {
                        dev: 2,
                        ..f.snapshot
                    });
                }
                f
            })
            .collect();
        files.push(file("a", 1, COUNT, 20 << 20));
        files.push(file("b", 1, COUNT + 1, 1024 << 20));
        let topo = nvme_topo(FsKind::Btrfs, FsKind::Ext4, false);
        let schedule = CopySchedule::new(&files, 8, 32, Some(topo));
        let ScheduleMode::CoScheduled {
            large,
            small_chunks,
            medium,
            ..
        } = schedule.mode
        else {
            panic!("a carga mista deve dividir o trabalho por tamanho");
        };
        assert_eq!(
            large.iter().map(|f| f.snapshot.ino).collect::<Vec<_>>(),
            [COUNT + 1, COUNT]
        );
        assert!(medium.is_empty());
        assert!(
            small_chunks
                .windows(2)
                .all(|pair| pair[0].payload_bytes >= pair[1].payload_bytes)
        );
        let mut seen = Vec::new();
        for chunk in small_chunks {
            let first = chunk.files[0];
            assert!(
                chunk
                    .files
                    .windows(2)
                    .all(|w| w[0].snapshot.ino + 1 == w[1].snapshot.ino)
            );
            for f in chunk.files {
                assert_eq!(f.source.parent(), first.source.parent());
                assert_eq!(target_parent(f), target_parent(first));
                seen.push(f.snapshot.ino);
            }
        }
        seen.sort_unstable();
        assert_eq!(seen, (0..COUNT).collect::<Vec<_>>());
    }

    #[test]
    fn pure_small_files_on_nvme_ext4_use_coupled_sliding_window_pool() {
        let files: Vec<PlannedFile> = (0..1024)
            .map(|i| file(&format!("d{}/f{i}", i % 32), 1, i as u64, 4 << 10))
            .collect();
        let topo = nvme_topo(FsKind::Ext4, FsKind::Ext4, true);
        let sched = CopySchedule::new(&files, 8, 32, Some(topo));
        match sched.mode {
            ScheduleMode::SmallPool {
                chunks,
                write_workers,
                decoupled,
                ..
            } => {
                assert!(!chunks.is_empty());
                assert_eq!(write_workers, 8);
                assert!(!decoupled);
            }
            _ => panic!("expected SmallPool for same-disk ext4 small files"),
        }
    }

    #[test]
    fn btrfs_small_files_cap_writers_to_four_while_keeping_high_readers() {
        let files: Vec<PlannedFile> = (0..1024)
            .map(|i| file(&format!("d{}/f{i}", i % 32), 1, i as u64, 4 << 10))
            .collect();
        let topo = nvme_topo(FsKind::Ext4, FsKind::Btrfs, false);
        let sched = CopySchedule::new(&files, 8, 32, Some(topo));
        match sched.mode {
            ScheduleMode::SmallPool {
                read_workers,
                write_workers,
                decoupled,
                ..
            } => {
                assert!(decoupled);
                assert_eq!(write_workers, 4);
                assert_eq!(read_workers, 16);
            }
            _ => panic!("expected decoupled SmallPool for ext4->btrfs small files"),
        }
        // Em orçamento conservador (Maquina DEV, budget <= 4), mantém modo acoplado L1-hot
        // com fronteira WILLNEED sem criar threads extras de leitura.
        let dev_sched = CopySchedule::new(&files, 4, 8, Some(topo));
        match dev_sched.mode {
            ScheduleMode::SmallPool {
                write_workers,
                decoupled,
                ..
            } => {
                assert!(!decoupled);
                assert_eq!(write_workers, 4);
            }
            _ => panic!("expected coupled SmallPool for budget <= 4 on btrfs"),
        }
    }

    #[test]
    fn hdd_serializes_and_sorts_by_inode_without_coscheduling() {
        let mut files: Vec<PlannedFile> = (0..256)
            .map(|i| file(&format!("d{}/f{i}", i % 4), 1, 1000 - i as u64, 4 << 10))
            .collect();
        files.push(file("big.bin", 1, 5, 256 << 20));
        let hdd = VolumeTopology {
            fs: FsKind::Ext4,
            media: MediaKind::Hdd,
            st_dev: 1,
            mount_dev: Some((8, 1)),
            disk_id: Some((8, 0)),
        };
        let topo = CopyTopology::from_volumes(hdd, hdd);
        let sched = CopySchedule::new(&files, 8, 32, Some(topo));
        match sched.mode {
            ScheduleMode::Flat {
                files,
                workers,
                stripe_workers,
                ..
            } => {
                assert_eq!(workers, 1);
                assert_eq!(stripe_workers, 1);
                assert_eq!(files[0].snapshot.ino, 5);
            }
            _ => panic!("HDD must never co-schedule random IOPS with sequential streams"),
        }
    }

    #[test]
    fn same_btrfs_subvolumes_stay_on_reflink_fast_path() {
        let files: Vec<PlannedFile> = (0..256)
            .map(|i| file(&format!("f{i}"), 53, i as u64, 4 << 10))
            .collect();
        let src = VolumeTopology {
            fs: FsKind::Btrfs,
            media: MediaKind::Nvme,
            st_dev: 53,
            mount_dev: Some((0, 35)),
            disk_id: Some((259, 0)),
        };
        let dst = VolumeTopology { st_dev: 58, ..src };
        let topo = CopyTopology::from_volumes(src, dst);
        let sched = CopySchedule::new(&files, 32, 32, Some(topo));
        match sched.mode {
            ScheduleMode::Flat { workers, .. } => assert_eq!(workers, 4),
            _ => panic!("same-FS Btrfs subvolumes should use Reflink flat schedule"),
        }
    }

    #[test]
    fn serial_budget_never_reorders_or_spawns_extra_workers() {
        let files = [file("x", 1, 20, 0), file("y", 1, 10, 500 << 20)];
        let topo = nvme_topo(FsKind::Ext4, FsKind::Btrfs, false);
        let sched = CopySchedule::new(&files, 1, 32, Some(topo));
        assert_eq!(sched.reported_workers, 1);
        match sched.mode {
            ScheduleMode::Flat {
                files,
                workers,
                stripe_workers,
                parallel_single,
                ..
            } => {
                assert_eq!(workers, 1);
                assert_eq!(stripe_workers, 1);
                assert!(!parallel_single);
                assert_eq!(files[0].snapshot.len, 0);
            }
            _ => panic!("budget=1 must stay Flat serial"),
        }
    }
}
