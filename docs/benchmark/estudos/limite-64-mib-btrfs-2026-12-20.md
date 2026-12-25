# GT Files · Antecipação de gravação a partir de 64 MiB no Btrfs

**20 de dezembro de 2026 · Versão 0.0.16 · [156 medições em 78 pares](limite-64-mib-btrfs-2026-12-20.csv)**

**Mantivemos o novo limite de 64 MiB.** Na cópia do Kingston KC3000 para o Samsung 9100 PRO, com quatro arquivos de 64 MiB fora do cache, o tempo até sincronizar os dados caiu **27,84%**. Com oito arquivos, caiu **37,09%**. A nova versão terminou a sincronização primeiro em todos os 32 pares desses dois cenários.

O benefício aparece principalmente depois que o motor devolve o resultado. Com quatro arquivos fora do cache, o retorno levou cerca de 1 ms a mais. Com dois dos quatro arquivos em memória, o retorno demorou 4,60 ms a mais e a sincronização terminou 8,22 ms antes. Quem acompanha apenas a janela de cópia pode perceber pouca diferença ou uma espera maior.

## Comparação direta

As setas indicam a mediana com o limite de **96 MiB → 64 MiB**. O retorno inclui o inventário e a cópia. O tempo até sincronizar inclui também enumerar, reabrir e chamar `sync_data` em cada arquivo de destino, em sequência. O teste não sincroniza o diretório. O aplicativo continua retornando assim que o motor conclui a cópia.

| Lote | Cache da origem | Retorno (ms) | Até sincronizar (ms) | Variação do tempo total | Taxa efetiva (GB/s) | Vitórias de 64 MiB até sincronizar |
|---|---|---:|---:|---:|---:|---:|
| 4 × 64 MiB | Vazio | 46,46 → 47,47 | 81,91 → 59,10 | **−27,84%** | 3,28 → 4,54 | 24/24 |
| 8 × 64 MiB | Vazio | 84,98 → 84,29 | 177,19 → 111,48 | **−37,09%** | 3,03 → 4,82 | 8/8 |
| 4 × 80 MiB | Vazio | 55,81 → 56,50 | 108,28 → 71,29 | **−34,16%** | 3,10 → 4,71 | 8/8 |
| 4 × 64 MiB | Dois em memória | 28,05 → 32,65 | 63,48 → 55,26 | −12,95% | 4,23 → 4,86 | 8/8 |
| 4 × 64 MiB | Todos em memória | 13,08 → 12,99 | 49,40 → 48,45 | −1,92% | 5,43 → 5,54 | 8/12 |
| 4 × 63 MiB | Vazio | 45,55 → 45,65 | 91,15 → 91,02 | −0,14% | 2,90 → 2,90 | 4/6 |
| 4 × 96 MiB | Vazio | 66,62 → 66,39 | 81,15 → 81,33 | +0,22% | 4,96 → 4,95 | 2/6 |
| 4 × 64 MiB, gravação contínua | Vazio | 53,50 → 53,53 | 64,20 → 64,36 | +0,25% | 4,18 → 4,17 | 3/6 |

Calculamos a variação antes de arredondar as medianas. A taxa efetiva divide os bytes lógicos pelo tempo até sincronizar, em GB decimais por segundo. São lotes curtos. A taxa sustentada do SSD em transferências longas pode ser diferente.

### Repetição do lote de quatro arquivos de 64 MiB

Na primeira série de 12 pares fora do cache, o tempo até sincronizar passou de 81,90 para 60,11 ms. Na segunda, com a ordem inicial invertida, passou de 82,32 para 58,72 ms. Nos 24 pares, a mediana do tempo gasto só para reabrir e sincronizar os arquivos caiu de **35,30 para 11,45 ms**. O percentil 90 do tempo total caiu de 87,72 para 61,03 ms, considerando o 22º menor valor de cada versão.

Os [44,8% do ensaio histórico](reteste-gravacao-btrfs-2026-12-20.md) comparavam quatro arquivos de **96 MiB** com uma referência sem antecipação. Agora os dois limites já antecipam a gravação nesse tamanho. A comparação direta de 96 MiB com 64 MiB isola o efeito de habilitar a antecipação em lotes menores.

## Quando a antecipação entrou em ação

No Linux, o [copiador](../../../src/platform/linux/copier.rs) usa o mesmo limite para selecionar o lote e para verificar o trecho restante de cada arquivo. No modo padrão, a regra exige transferência entre volumes locais para Btrfs, pelo menos três executores e três arquivos iniciais de pelo menos 64 MiB, com o maior até o dobro do menor. Cada arquivo depende ainda de indício de leitura em disco no primeiro bloco. As regras para um ou dois arquivos e para gravação contínua foram preservadas.

Em 14 cópias separadas, contamos as chamadas de `sync_file_range` com `SYNC_FILE_RANGE_WRITE`. A instrumentação ficou desativada durante as 156 medições.

| Lote de quatro arquivos | Pedidos com limite de 96 MiB | Pedidos com limite de 64 MiB |
|---|---:|---:|
| 64 MiB, fora do cache | 0 | 63 em quatro arquivos |
| 64 MiB, dois em memória | 0 | 32 em dois arquivos |
| 64 MiB, todos em memória | 0 | 0 |
| 80 MiB, fora do cache | 0 | 79 em quatro arquivos |
| 63 MiB, fora do cache | 0 | 0 |
| 96 MiB, fora do cache | 95 | 95 |
| 64 MiB, gravação contínua, fora do cache | 63 | 63 |

Com todos os arquivos em memória, abaixo de 64 MiB, a 96 MiB e em gravação contínua, as duas versões fizeram os mesmos pedidos. As pequenas diferenças de tempo nesses controles podem decorrer da variação entre rodadas.

## Método e verificação

- O Kingston KC3000 usa ext4. O Samsung 9100 PRO de 1 TB usa Btrfs com `compress=zstd:1`, `ssd` e `noatime`. O sistema rodava Linux 7.3.9-1-cachyos e Rust 1.100.1.
- Compilamos o [teste de cópia](../../../tests/bench_release.rs) em Release, com `--locked --no-default-features`, antes e depois da mudança. O único ajuste de produção foi a constante `BTRFS_BATCH_MIN`. Usamos 32 leitores de inventário e até oito executores, um por arquivo. Cada par copiou a mesma pasta em destinos temporários novos. Alternamos a ordem a cada par e aguardamos 45 ms após cada execução.
- Os arquivos sintéticos usaram `random.Random(20261220)` do Python, reiniciado por pasta, com blocos de 1 MiB e mais 17 bytes por unidade do índice, começando em zero. Para cada rodada, lemos os arquivos que deveriam ficar em memória e aplicamos `POSIX_FADV_DONTNEED` apenas aos demais arquivos de teste. Conferimos a residência com `fincore`.
- No CSV, `old96` é a referência e `new64` é a nova versão. O par é identificado por `series` e `pair`. A primeira linha da tabela reúne `cold-a` e `cold-b`. Os contadores `disk_read` e `disk_written` abrangem os dispositivos inteiros durante o processo, inclusive a verificação, e não entram no cálculo da taxa.
- **688 arquivos conferidos por SHA-256** após a cronometragem, sem divergências. O teste com um arquivo bloqueado preservou o conteúdo anterior e incluiu apenas as cópias concluídas em Desfazer, nos dois modos de gravação.
- A interface da versão Release copiou quatro e oito arquivos em Xvfb. Os 12 arquivos corresponderam às origens, com zero erros. As duas execuções serviram para validar a interface e ficaram fora das medianas.
