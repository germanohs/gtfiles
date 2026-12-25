# GT Files · Cópia simultânea de arquivos grandes para o Samsung com Btrfs

**20 de dezembro de 2026 · Versão 0.0.16 · [88 medições em CSV](lotes-grandes-btrfs-2026-12-20.csv)**

Ao copiar quatro arquivos de 320 MiB do Kingston KC3000 para o Samsung 9100 PRO, o tempo mediano até sincronizar os dados caiu de **292 para 214 ms**. O motor informou a conclusão em 200 ms, ante 198 ms na versão anterior. Em três arquivos de 1 GiB, o ganho foi menor, de 580 para 541 ms, com vantagem em dois dos três pares.

A melhoria mais perceptível no tempo de retorno com a origem fora do cache ocorreu com **dois arquivos de 320 MiB em gravação contínua**. Nesse caso, o motor já espera pelos dados antes de publicar os arquivos e passou de 131 para 113 ms, uma redução de 13,8%. No modo padrão, o principal ganho foi reduzir o trabalho de gravação pendente depois do retorno.

## Modo padrão com a origem fora do cache

As setas comparam as medianas da versão anterior e da nova. **Retorno** inclui inventário, cópia e publicação pelo motor. **Até sincronizar** mede, desde o mesmo início, o tempo até enumerar, reabrir e sincronizar os arquivos no destino. **Variação** compara as medianas até sincronizar. **Pares** conta em quantos pares a versão nova concluiu a sincronização antes da anterior.

| Lote | Retorno (ms) | Até sincronizar (ms) | Variação | Pares |
|---|---:|---:|---:|---:|
| 2 × 320 MiB | 105,03 → 107,68 | 166,68 → 114,80 | −31,1% | 4/4 |
| 3 × 96 MiB selecionados | 50,18 → 52,24 | 94,34 → 62,22 | −34,1% | 3/3 |
| 4 × 96 MiB | 65,15 → 65,59 | 112,18 → 78,74 | −29,8% | 4/4 |
| 8 × 96 MiB | 123,84 → 122,20 | 201,87 → 147,99 | −26,7% | 4/4 |
| 4 × 320 MiB | 197,79 → 200,11 | 292,47 → 214,09 | −26,8% | 3/3 |
| 3 × 1 GiB | 535,53 → 525,76 | 580,15 → 541,41 | −6,7% | 2/3 |
| 4 × 160 MiB compressíveis | 103,41 → 105,50 | 187,73 → 127,04 | −32,3% | 3/3 |

Os resultados variam com o disco, o cache, a compressão e a atividade concorrente. Com três arquivos de 1 GiB, o tempo até sincronizar variou de 528 a 595 ms antes e de 535 a 563 ms depois. As amostras curtas medem a operação completa nestes dois SSDs. Elas não permitem prever a taxa sustentada de gravação de uma unidade inteira.

## Gravação contínua, cache e sincronização em paralelo

Cada linha altera uma condição em relação ao teste padrão. A gravação contínua mantém a chamada a `sync_data` antes da publicação e a medição posterior repete essa chamada. Na última linha, só o teste de sincronização após o retorno foi paralelizado. A redução nessa linha confirma que o ganho também aparece quando os arquivos são sincronizados em paralelo.

| Lote | Retorno (ms) | Até sincronizar (ms) | Variação | Pares |
|---|---:|---:|---:|---:|
| 2 × 320 MiB em modo contínuo | 130,97 → 112,88 | 136,76 → 118,16 | −13,6% | 3/3 |
| 2 × 320 MiB em cache | 48,05 → 38,37 | 156,26 → 140,38 | −10,2% | 3/3 |
| 4 × 96 MiB em cache | 20,27 → 19,67 | 95,46 → 94,79 | −0,7% | 3/3 |
| 4 × 96 MiB com sincronização paralela | 67,24 → 66,74 | 109,05 → 72,53 | −33,5% | 3/3 |

## Lotes que mantiveram o caminho anterior

Na avaliação preliminar, antecipar a gravação de quatro arquivos de 64 MiB aumentou o tempo de retorno de 39 para 47 ms. No lote misto, o retorno passou de 146 para 161 ms e a sincronização teve pouca variação. Por isso, a versão final exige tamanhos mínimos e leva em conta o equilíbrio entre os três primeiros arquivos. Os testes finais desses controles estão abaixo. Os ensaios preliminares ficaram fora do CSV.

| Lote | Retorno (ms) | Até sincronizar (ms) | Variação | Pares |
|---|---:|---:|---:|---:|
| 7 arquivos de tamanhos variados | 145,78 → 145,75 | 211,05 → 210,79 | −0,1% | 1/3 |
| 4 × 64 MiB | 47,80 → 48,16 | 101,74 → 102,70 | +0,9% | 1/3 |
| 2 × 320 MiB com apenas duas vagas | 105,48 → 108,05 | 214,71 → 217,77 | +1,4% | 0/2 |

## Ajuste aplicado no Linux

O [planejador](../../../src/app/file_operations/copy.rs) informa ao [copiador](../../../src/platform/linux/copier.rs) o número de executores e as vagas da operação depois de dividir os recursos com outros trabalhos. A clonagem e a cópia nativa continuam com prioridade. Os ajustes entram após uma recusa com `EXDEV` entre sistemas locais reconhecidos, com Btrfs confirmado no descritor de destino.

- **Dois arquivos de pelo menos 256 MiB cada**, com dois executores e quatro vagas disponíveis, podem usar [um leitor auxiliar por arquivo](../../../src/platform/linux/copier/pipeline.rs). Cada leitor trabalha com dois blocos de 2 MiB em trechos contíguos de pelo menos 256 MiB. O total de buffers ativos do par é de 8 MiB. Com menos de quatro vagas, os dois executores seguem pelo caminho anterior.
- **Três ou mais executores** usam `sendfile` sem leitores adicionais. Se os três primeiros arquivos da fila têm pelo menos 96 MiB cada e o maior tem até o dobro do tamanho do menor, o modo padrão pode antecipar a gravação em trechos de pelo menos 96 MiB. Os executores continuam verificando cancelamento entre blocos de até 4 MiB.
- Para decidir se vale antecipar a escrita no modo padrão, o leitor novo verifica se houve entrada de blocos na primeira leitura. Em `sendfile`, o executor compara o contador da thread antes e depois da primeira transferência daquele trecho. Assim, o acesso ao disco de um arquivo anterior não ativa a antecipação no seguinte. O contador é uma estimativa e pode incluir outras leituras da thread.
- Um pedido de gravação antecipada usa `sync_file_range` com `SYNC_FILE_RANGE_WRITE`. Se o kernel recusar o recurso, os pedidos param naquele trecho. A gravação contínua mantém a espera pelos dados antes da publicação. O modo padrão ainda pode concluir com gravação pendente. O teste não sincroniza o diretório pai.

## Método e reprodução

A referência já incluía o [ajuste para um único arquivo grande](arquivos-grandes-btrfs-2026-12-20.md). Foram usados o Kingston KC3000 em ext4 (`/mnt/KC3000`) e o Samsung 9100 PRO de 1 TB em Btrfs (`/var/tmp`, `compress=zstd:1`, `ssd`, `noatime`), com Core i9-14900HX, Linux 7.3.9-1-cachyos e Rust 1.100.1. A configuração do sistema e a montagem permaneceram intactas.

1. Compile o [teste de cópia](../../../tests/bench_release.rs) das duas versões em diretórios isolados. Use uma pasta de origem por cenário e uma pasta de trabalho no destino. O teste cria uma subpasta temporária nova a cada execução.
2. Para os dados sintéticos, reinicie `random.Random(20261220)` do Python por conjunto e grave blocos de `randbytes(1 << 20)`. Acrescente `17 * i` bytes aleatórios ao arquivo de índice `i`, começando em zero, para testar finais desalinhados. Os lotes menores de 96 e 320 MiB usam os primeiros arquivos dos respectivos conjuntos. Nos dados compressíveis, cada MiB é formado por `randbytes(32768) * 32`. O lote misto tem arquivos de 360, 224, 154, 85, 26, 1 e 0 MiB antes desses acréscimos.
3. Após criar e sincronizar os arquivos de origem, use `POSIX_FADV_DONTNEED` apenas nesses arquivos antes de cada medição sem cache. Para o cenário com cache, leia cada arquivo por inteiro. Confirme com `fincore` se a quantidade de bytes residentes é zero ou corresponde ao tamanho total arredondado para páginas de 4 KiB por arquivo. Alterne a ordem das versões a cada par.
4. Use o comando abaixo com o executável de teste gerado em `BIN`, a pasta de origem em `SRC` e a pasta de trabalho em `WORK`. Para variar os cenários, ajuste `GT_BENCH_CONTINUOUS=1`, `GT_BENCH_SELECTION=1`, `GT_BENCH_FLUSH=parallel` ou `GT_BENCH_WORKERS=2`, um por vez.

```bash
GT_NO_BUMP=1 CARGO_TARGET_DIR=target/medicao-lotes \
  cargo test --locked --release --no-default-features --test bench_release --no-run

GT_CASE=copy GT_BENCH_SRC="$SRC" GT_BENCH_WORK="$WORK" \
  GT_BENCH_SCANNERS=32 GT_BENCH_WORKERS=8 RAYON_NUM_THREADS=8 \
  GT_BENCH_CONTINUOUS=0 GT_BENCH_SELECTION=0 GT_BENCH_FLUSH=1 GT_VERIFY=1 \
  "$BIN" --ignored --exact release_comparison --nocapture
```

O CSV registra `base` e `balanced` para a referência e a versão final. `budget` é o limite de threads e `workers` conta os executores da fila, sem incluir leitores auxiliares. `return_ms` e `sync_ms` correspondem às duas colunas de tempos. Os contadores globais `disk_read` e `disk_written` incluem a verificação e outras atividades dos dispositivos. A partir de 1 GiB o motor pede ao Linux que libere as páginas limpas, por isso a conferência pode reler a origem.

## Verificações adicionais

- As 88 medições somaram 342 arquivos e 65,9 GiB lógicos. Todos passaram pela conferência de SHA-256 fora do cronômetro.
- Em um lote de oito arquivos com quatro executores, a instrumentação registrou 96 pedidos de gravação antecipada nos quatro arquivos fora do cache e nenhum nos quatro em memória. Uma recusa simulada de `EOPNOTSUPP` limitou os pedidos a um por arquivo e manteve a cópia íntegra.
- O teste `large_btrfs_batch_only_commits_completed_files` bloqueou uma das origens em seleções de dois e quatro arquivos, nos dois modos. O destino anterior ficou intacto. Apenas as cópias concluídas entraram no registro de Desfazer, sem bytes pendentes nem indicação incorreta de 100%.
- A versão release em Xvfb copiou dois arquivos de 320 MiB em gravação contínua, oito de 96 MiB no modo padrão e dois arquivos esparsos de 512 MiB mais 10 bytes. Os 12 arquivos passaram na comparação byte a byte e os dois esparsos continuaram ocupando cerca de 320 MiB cada.
