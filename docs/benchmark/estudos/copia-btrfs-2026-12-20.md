# GT Files · Cópia para o Samsung com Btrfs

**20 de dezembro de 2026 · Versão 0.0.16 · [464 medições](copia-btrfs-2026-12-20.csv)**

Do Kingston KC3000 (ext4) para o Samsung 9100 PRO (Btrfs), a cópia de 4.096 arquivos de 4 KiB levou **35,5% menos tempo em uma pasta única e 38,2% menos com 64 subpastas**. Ao repetir, as reduções foram 34,3% e 31,9%. Nos dois cenários a versão nova terminou antes em 20 dos 22 pares. O ganho diminuiu quando o teste incluiu a sincronização de todos os arquivos.

O resultado depende da seleção e do hardware. Ao copiar 4.096 arquivos selecionados individualmente, o tempo de retorno aumentou 11,3% na série inicial e caiu 13,0% na repetição. Para 16.384 arquivos fora do cache, houve empate no número de pares favoráveis a cada versão.

## Ajuste aplicado

No Linux, o [planejador de cópia](../../../src/app/file_operations/copy_schedule.rs) agora usa até **cinco executores** para muitos arquivos pequenos vindos de outro volume local com destino Btrfs. Ele dá preferência aos núcleos de desempenho disponíveis em CPUs híbridas e mantém a distribuição de um arquivo por vez. O teto definido pelo usuário continua valendo.

A estratégia se aplica a partir de 64 arquivos por executor disponível antes do novo limite, com mais de um executor, algum conteúdo e nenhum arquivo maior que 128 KiB. Com o perfil de oito executores, o mínimo usual é 512 arquivos. O motor usa o volume da origem e o sistema de arquivos do destino. Não depende da marca do SSD. A origem precisa estar em um só volume local reconhecido. Cópias entre subvolumes Btrfs continuam fora desse ajuste.

A leitura antecipada é ativada por indícios de leitura do disco. A distância passou para quatro arquivos por executor, até 20 itens. A janela menor permitiu retirar o corte anterior de 32 MiB por operação no Btrfs. O pedido de gravação antecipada por arquivo pequeno foi descartado nos ensaios preliminares pelo custo de sincronização. A publicação atômica, a gravação contínua de arquivos grandes, a compressão e as opções de montagem permanecem como antes.

## Retorno do motor

Tempos medianos em milissegundos da [versão anterior](arquivos-pequenos-ssd-2026-12-20.md) para a atual. O tempo inclui inventário, cópia e publicação. O Linux ainda pode ter gravações pendentes no retorno. **Variação** compara as duas medianas. **Por par** é a mediana das variações percentuais calculadas rodada a rodada. **Pares** conta os casos em que a versão nova terminou antes. Valores negativos indicam redução de tempo.

### Origem fora do cache

As séries `default` e `lots` usaram o perfil padrão, com 32 leitores de inventário e até oito executores antes do ajuste.

| Conjunto | Retorno (ms) | Variação | Por par | Pares |
|---|---:|---:|---:|---:|
| 4.096 × 4 KiB em 64 subpastas | 62,32 → 38,54 | −38,2% | −37,6% | 7/8 |
| 4.096 × 4 KiB em pasta única | 62,08 → 40,03 | −35,5% | −37,5% | 7/8 |
| 4.096 × 4 KiB selecionados | 48,49 → 53,95 | +11,3% | +11,3% | 1/8 |
| 4.096 × 512 B | 38,64 → 37,67 | −2,5% | −4,3% | 5/8 |
| 4.096 variados | 55,83 → 39,24 | −29,7% | −32,9% | 8/8 |
| 4.096 × 8 KiB de texto | 60,17 → 41,41 | −31,2% | −30,7% | 8/8 |
| 2.048 × 16 KiB | 45,50 → 21,91 | −51,8% | −49,5% | 8/8 |
| 1.024 × 64 KiB | 22,89 → 13,65 | −40,3% | −38,7% | 8/8 |
| 512 × 128 KiB | 14,95 → 11,43 | −23,6% | −22,6% | 8/8 |
| 16.384 × 4 KiB | 231,85 → 208,90 | −9,9% | −1,2% | 3/6 |

### Repetição com 4.096 arquivos

A série `repeat` repetiu a pasta única, as subpastas e a seleção avulsa após a divergência observada nessa última. Na seleção, o teste entrega os caminhos já ordenados. A leitura da área de transferência e o redesenho da janela ficam fora da medição.

| Conjunto | Retorno (ms) | Variação | Por par | Pares |
|---|---:|---:|---:|---:|
| 4.096 × 4 KiB em 64 subpastas | 56,12 → 38,21 | −31,9% | −31,9% | 13/14 |
| 4.096 × 4 KiB em pasta única | 62,41 → 41,01 | −34,3% | −34,4% | 13/14 |
| 4.096 × 4 KiB selecionados | 75,18 → 65,37 | −13,0% | −14,7% | 13/14 |

### Tempo total até sincronizar os dados

As séries `sync` e `sync-lots` mediram a cópia a frio mais a enumeração, a reabertura e a chamada de `sync_data` para cada arquivo no destino. Esse trabalho adicional foi feito pelo teste, com 32 threads do Rayon inicializadas antes da cópia. As colunas `list_ms` e `fdatasync_ms` no CSV separam a enumeração e a reabertura com sincronização. Não houve sincronização explícita dos diretórios nem do volume inteiro.

| Conjunto | Até sincronizar (ms) | Variação | Por par | Pares |
|---|---:|---:|---:|---:|
| 4.096 × 4 KiB em 64 subpastas | 535,83 → 492,28 | −8,1% | −6,6% | 5/6 |
| 4.096 × 4 KiB em pasta única | 559,18 → 528,48 | −5,5% | −3,8% | 4/6 |
| 4.096 × 4 KiB selecionados | 527,74 → 519,05 | −1,6% | +2,0% | 2/6 |
| 4.096 variados | 513,68 → 551,75 | +7,4% | +9,2% | 2/6 |
| 4.096 × 8 KiB de texto | 575,41 → 541,30 | −5,9% | −6,6% | 5/6 |
| 1.024 × 64 KiB | 180,73 → 167,85 | −7,1% | −3,1% | 4/6 |
| 512 × 128 KiB | 102,50 → 99,52 | −2,9% | −3,7% | 4/6 |
| 16.384 × 4 KiB | 349,87 → 340,32 | −2,7% | −3,7% | 5/6 |

Nos arquivos de tamanhos variados, o tempo até sincronizar subiu 7,4% na primeira série e caiu 10,7% na repetição `sync-repeat` (580,62 → 518,71 ms, cinco de oito pares favoráveis). O efeito sobre a sincronização nesse cenário permanece inconclusivo.

### Origem em cache

A série `cached` mostra o retorno quando os dados já estavam em memória.

| Conjunto | Retorno (ms) | Variação | Por par | Pares |
|---|---:|---:|---:|---:|
| 4.096 × 4 KiB em 64 subpastas | 37,99 → 37,64 | −0,9% | −3,3% | 3/5 |
| 4.096 × 4 KiB em pasta única | 47,41 → 40,60 | −14,4% | −21,5% | 5/5 |
| 4.096 × 4 KiB selecionados | 48,23 → 46,92 | −2,7% | −1,1% | 4/5 |
| 4.096 variados | 40,67 → 38,06 | −6,4% | −3,4% | 5/5 |
| 512 × 128 KiB | 5,92 → 6,21 | +4,8% | −0,6% | 3/5 |
| 16.384 × 4 KiB | 192,48 → 166,12 | −13,7% | −14,1% | 4/5 |

### Controles

Em `unbound`, as duas versões rodaram com `GT_DISABLE_COPY_AFFINITY=1`. A diferença menor nas 64 subpastas sugere que a preferência pelos núcleos de desempenho contribuiu para o ganho neste computador.

| Conjunto | Retorno (ms) | Variação | Por par | Pares |
|---|---:|---:|---:|---:|
| 4.096 × 4 KiB em 64 subpastas | 57,07 → 54,91 | −3,8% | −4,1% | 5/6 |
| 4.096 × 4 KiB selecionados | 76,25 → 74,20 | −2,7% | −0,6% | 3/6 |
| 4.096 variados | 66,23 → 54,35 | −17,9% | −17,5% | 5/6 |

Em `control`, ambos os conjuntos ficaram fora da nova regra. Os dois dividiram as vitórias entre as versões. A oscilação mesmo sem mudar a política de cópia aconselha cautela com séries curtas.

| Conjunto | Retorno (ms) | Variação | Por par | Pares |
|---|---:|---:|---:|---:|
| 256 × 256 KiB | 13,03 → 15,91 | +22,2% | +25,0% | 2/4 |
| 1 × 128 MiB | 31,55 → 28,28 | −10,4% | −10,4% | 2/4 |

## Verificação e reprodução

- CachyOS com Linux 7.3.9-1-cachyos, Intel Core i9-14900HX e Rust 1.100.1. O Samsung estava montado com compressão zstd nível 1. A máquina continuou em uso. Os contadores dos dispositivos incluem a atividade de outros processos e a verificação dos arquivos.
- O mesmo [teste de desempenho](../../../tests/bench_release.rs) foi compilado em modo release nas duas versões. Cada cenário teve um aquecimento descartado por versão, ordem alternada dentro dos pares e diretório temporário novo por cópia. Não foi aplicada afinidade externa. A aplicação teve liberdade para ajustar seus executores.
- Antes de cada rodada, o teste externo usou `POSIX_FADV_DONTNEED` só nos arquivos do conjunto a frio ou leu o conjunto a quente. O `fincore` conferiu os bytes residentes. Os metadados podiam permanecer em cache. As 464 cópias conferiram contadores e SHA-256 de **1.999.880 arquivos** após a cronometragem.
- Os dados seguem o [mesmo gerador da comparação entre SSDs](arquivos-pequenos-ssd-2026-12-20.md#método-de-comparação), com semente 20261220 por conjunto. Os arquivos de texto repetem o índice e a frase `uma linha de dados para o teste de compressao do sistema de arquivos` até 8 KiB. As séries `tiny`, `tree`, `text` e `mix` usam 64 subpastas. A série `big` usa 128 e `med` usa 32. As demais usam uma pasta única.
- No executável Linux em X11 isolado, a cópia de 4.096 e 16.384 arquivos de 4 KiB e de 512 arquivos de 128 KiB usou cinco executores. Com 256 arquivos de 256 KiB, usou oito. As quatro operações terminaram sem erros. A comparação recursiva confirmou o conteúdo dessas cópias e de outra seleção de 4.096 itens colada via Ctrl+V.

Para medir uma rodada com a origem já preenchida, use uma pasta de trabalho existente no outro SSD, fora da origem. O comando não altera o cache de leitura antes da cópia.

```bash
GT_NO_BUMP=1 CARGO_TARGET_DIR=target/medicao-btrfs \
GT_BENCH_SRC=/caminho/origem GT_BENCH_WORK=/outro/volume/trabalho \
GT_CASE=copy GT_VERIFY=1 RAYON_NUM_THREADS=32 \
GT_BENCH_SCANNERS=32 GT_BENCH_WORKERS=8 \
cargo test --release --locked --no-default-features \
  --test bench_release -- --ignored --exact release_comparison --nocapture
```

Para medir a sincronização adicional, inclua `GT_BENCH_FLUSH=parallel`. Para selecionar individualmente os arquivos de uma pasta plana, inclua `GT_BENCH_SELECTION=1`.
