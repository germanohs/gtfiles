# GT Files · Antecipação de gravação a partir de 32 MiB no Btrfs

**20 de dezembro de 2026 · Versão 0.0.16 · [296 medições em 148 pares](limite-32-mib-btrfs-2026-12-20.csv)**

**Com o limite de 32 MiB, os dados terminaram de sincronizar antes em todos os 82 pares de lotes fora do cache que passaram a usar antecipação.** A maior redução foi de 33,62% com quatro arquivos de 48 MiB. Com quatro arquivos de 32 MiB exatos, o tempo caiu 21,84%. Com oito de aproximadamente 32 MiB, caiu 28,04%.

O motor de cópia demorou mais para retornar em 74 desses 82 pares. Com quatro arquivos de 32 MiB exatos, o retorno levou mais 1,54 ms, enquanto o tempo total até sincronizar caiu 11,04 ms. Quem acompanha a janela pode ver a operação terminar um pouco mais tarde, mesmo com menos dados pendentes de gravação.

## Resultados no Kingston KC3000 → Samsung 9100 PRO

As setas mostram as medianas com o **limite anterior de 64 MiB → novo limite de 32 MiB**. O retorno inclui o inventário e a cópia. O tempo até sincronizar inclui também a enumeração, a reabertura e a chamada de `sync_data` em cada arquivo do destino, em sequência. Essa etapa adicional pertence ao teste e não sincroniza o diretório.

| Lote | Origem | Retorno (ms) | Até sincronizar (ms) | Variação até sincronizar | Taxa efetiva (GB/s) | Sincronização mais rápida com limite de 32 MiB |
|---|---|---:|---:|---:|---:|---:|
| 4 × 32 MiB | Fora do cache | 27,60 → 30,91 | 56,48 → 44,15 | −21,83% | 2,38 → 3,04 | 24/24 |
| 4 × 32 MiB exatos | Fora do cache | 25,03 → 26,57 | 50,56 → 39,51 | −21,84% | 2,65 → 3,40 | 24/24 |
| 8 × 32 MiB | Fora do cache | 47,02 → 47,94 | 103,48 → 74,46 | −28,04% | 2,59 → 3,60 | 16/16 |
| 4 × 48 MiB | Fora do cache | 38,91 → 41,90 | 83,16 → 55,20 | −33,62% | 2,42 → 3,65 | 10/10 |
| 4 × 63 MiB | Fora do cache | 47,83 → 51,15 | 84,09 → 63,66 | −24,30% | 3,14 → 4,15 | 8/8 |
| 4 × 32 MiB | Dois em memória | 22,05 → 25,11 | 49,03 → 45,09 | −8,05% | 2,74 → 2,98 | 15/16 |
| 4 × 32 MiB | Todos em memória | 7,26 → 7,19 | 33,86 → 32,84 | −3,01% | 3,96 → 4,09 | 11/24 |
| 4 × 31 MiB | Fora do cache | 27,38 → 27,68 | 51,04 → 51,04 | −0,01% | 2,55 → 2,55 | 2/6 |
| 4 × 64 MiB | Fora do cache | 51,09 → 51,67 | 63,04 → 63,51 | +0,75% | 4,26 → 4,23 | 2/8 |
| 4 × 32 MiB, contínua | Fora do cache | 37,30 → 36,15 | 48,01 → 47,09 | −1,91% | 2,80 → 2,85 | 7/12 |

Na série de 32 MiB exatos, os quatro arquivos têm exatamente 33.554.432 bytes cada. Nas demais, como no [teste anterior de 96 para 64 MiB](limite-64-mib-btrfs-2026-12-20.md), cada arquivo recebe mais 17 bytes por unidade do índice, a partir de zero. Esses bytes extras mudam o tamanho do último bloco. Por isso apresentamos separadamente os dois lotes de quatro arquivos de 32 MiB.

Calculamos as diferenças e porcentagens antes de arredondar as medianas. A taxa divide o tamanho lógico do lote pelo tempo até sincronizar, em GB decimais por segundo. Esses lotes curtos não medem a velocidade sustentada em transferências longas.

## O que a repetição confirmou

- **Quatro arquivos de 32 MiB exatos.** O tempo até sincronizar caiu de 48,85 para 41,73 ms nos primeiros 12 pares e de 50,56 para 36,90 ms nos outros 12. Nas 24 comparações, a mediana só da etapa de reabrir e sincronizar os arquivos caiu de 23,97 para 11,93 ms.
- **Oito arquivos de aproximadamente 32 MiB.** A redução foi de 24,30% e 34,38% nas duas séries de oito pares. O tempo de retorno combinado aumentou 0,92 ms.
- **Dois arquivos em memória.** O novo limite diminuiu o tempo total em 15 dos 16 pares. O retorno ficou mais lento em todos os 16.
- **Todos em memória.** A primeira série indicou aumento de 6,34% no tempo total. Na repetição, as medianas foram 30,93 e 30,92 ms. O novo limite venceu apenas 11 dos 24 pares. Não houve ganho consistente nessa condição.
- **Controles.** Com 31 MiB e 64 MiB, a diferença entre as medianas ficou abaixo de 1%. Em gravação contínua, as duas séries variaram em sentidos opostos. Os pedidos de gravação foram iguais entre versões nessas três condições.

## Verificação do limite

O [copiador Linux](../../../src/platform/linux/copier.rs) usa `BTRFS_BATCH_MIN` para avaliar a fila e cada trecho restante. O modo padrão exige transferência entre volumes locais para Btrfs, pelo menos três executores e três arquivos iniciais de pelo menos 32 MiB, com o maior até o dobro do menor. Cada trecho depende de indício de leitura em disco no primeiro bloco. A mudança preserva as regras para um arquivo, dois arquivos e gravação contínua.

Em 22 cópias adicionais, registramos as chamadas de `sendfile` e `sync_file_range` sem incluir essas execuções nos tempos. Cada pedido de antecipação usou 4 MiB e `SYNC_FILE_RANGE_WRITE`. Os pedidos retornaram com sucesso. O copiador deixa o último bloco de cada arquivo para o fluxo normal.

| Lote | Pedidos com limite de 64 MiB | Pedidos com limite de 32 MiB |
|---|---:|---:|
| 4 × 31 MiB | 0 | 0 |
| 3 × 32 MiB exatos e um arquivo com um byte a menos | 0 | 21, apenas nos três maiores |
| 4 × 32 MiB exatos | 0 | 28 |
| 4 × 32 MiB | 0 | 31 |
| 4 × 32 MiB, dois em memória | 0 | 16, apenas nos dois fora do cache |
| 4 × 32 MiB, todos em memória | 0 | 0 |
| 8 × 32 MiB | 0 | 63 |
| 4 × 48 MiB | 0 | 47 |
| 4 × 63 MiB | 0 | 60 |
| 4 × 64 MiB | 63 | 63 |
| 4 × 32 MiB, gravação contínua | 31 | 31 |

## Método e integridade

- Origem no Kingston KC3000 com ext4 e destino no Samsung 9100 PRO de 1 TB com Btrfs, `compress=zstd:1`, `ssd` e `noatime`. Linux 7.3.9-1-cachyos e Rust 1.100.1.
- Compilamos o [teste de cópia](../../../tests/bench_release.rs) em Release com `--locked --no-default-features` antes e depois da alteração. O único ajuste de produção foi o limite. O SHA-256 do executável de referência coincidiu com o da variante de 64 MiB do ensaio anterior.
- Cada par usou a mesma pasta sintética de origem, destinos temporários novos, 32 leitores de inventário e até oito executores, um por arquivo. Alternamos a ordem das versões a cada par e esperamos 45 ms após cada execução. Após as primeiras 220 medições, repetimos 76 com a ordem inicial invertida para conferir os casos de 32 MiB exatos, cache parcial, cache completo e gravação contínua.
- Geramos blocos de 1 MiB com `random.Random(20261220)` do Python, reiniciado por pasta. Antes de cada execução, lemos os arquivos que deveriam ficar em memória e aplicamos `POSIX_FADV_DONTNEED` aos demais arquivos de teste. Conferimos os bytes residentes com `fincore`.
- No CSV, `old64` e `new32` identificam os limites. Cada par usa a chave `series` e `pair`. As séries com sufixos `-a` e `-b` foram agrupadas com as do mesmo cenário. Os contadores de disco abrangem o dispositivo inteiro durante a execução, inclusive a verificação. A taxa usa apenas os bytes lógicos e o tempo até sincronizar.
- Verificamos **1.312 arquivos por SHA-256** após as medições, sem divergências. O teste com um arquivo bloqueado preservou o destino anterior e registrou em Desfazer somente as cópias concluídas. A interface Release em Xvfb copiou mais 12 arquivos em dois lotes sem erros. A comparação byte a byte confirmou o conteúdo.
