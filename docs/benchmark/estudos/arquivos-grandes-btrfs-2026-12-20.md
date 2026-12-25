# GT Files · Arquivos grandes do Kingston para o Samsung com Btrfs

**20 de dezembro de 2026 · Versão 0.0.16 · [142 medições em CSV](arquivos-grandes-btrfs-2026-12-20.csv)**

Na cópia de um arquivo de **4 GiB**, o tempo mediano até a sincronização dos dados caiu de **1,07 s para 0,83 s**. A versão nova terminou antes em dois dos três pares. Com **1 GiB**, o tempo caiu de **370 para 198 ms** nos testes com a escolha normal de CPU. Limitando as duas versões aos mesmos núcleos de desempenho, a redução foi de **232 para 196 ms**. O ganho depende da distribuição das threads entre os núcleos e de quanto da origem já está em memória.

Os 178 arquivos copiados nas 142 medições passaram na comparação por SHA-256. A soma dos tamanhos lógicos foi de 103,1 GiB.

## Com a origem fora do cache

As tabelas mostram as medianas de tempo em milissegundos, da versão anterior para a nova. **Retorno** vai até a conclusão informada pelo motor. **Até sincronizar** inclui a espera pelos dados no destino. A variação compara as duas medianas dessa segunda coluna de tempos. **Pares** conta quantas vezes a versão nova terminou a sincronização antes da anterior. Valores negativos de variação indicam menos tempo.

| Arquivo | Modo | Retorno (ms) | Até sincronizar (ms) | Variação | Pares |
|---|---|---:|---:|---:|---:|
| 320 MiB aleatórios | Padrão | 81,25 → 64,19 | 128,85 → 101,35 | −21,3% | 6/6 |
| 320 MiB aleatórios | Contínuo | 85,22 → 68,11 | 87,67 → 70,48 | −19,6% | 6/6 |
| 1 GiB aleatório | Padrão | 366,60 → 194,33 | 370,33 → 198,46 | −46,4% | 5/5 |
| 1 GiB aleatório | Contínuo | 293,39 → 202,61 | 296,22 → 205,06 | −30,8% | 5/5 |
| 4 GiB aleatórios | Padrão | 887,34 → 822,42 | 1066,13 → 829,93 | −22,2% | 2/3 |
| 320 MiB compressíveis | Padrão | 98,92 → 65,33 | 133,10 → 98,63 | −25,9% | 4/4 |
| 320 MiB compressíveis | Contínuo | 134,60 → 86,41 | 136,91 → 88,66 | −35,2% | 3/4 |
| 1 GiB compressível | Padrão | 283,00 → 240,09 | 301,40 → 255,84 | −15,1% | 6/6 |

A referência variou de 226 a 385 ms no arquivo aleatório de 1 GiB no modo padrão. A nova versão variou de 192 a 218 ms. No teste de 4 GiB, o tempo até o retorno do motor caiu 7,3%. O restante da diferença entre as medianas inclui uma espera de 179 ms após o retorno em uma das três rodadas da versão anterior. Houve variação nos contadores globais de escrita no Samsung. A amostra é pequena para estimar a taxa de gravação sustentada do SSD.

## Com os mesmos núcleos de desempenho

As duas versões usaram apenas as CPUs lógicas de 0 a 15, com a origem fora do cache. Na gravação contínua, a diferença caiu para 1,8%. Isso indica que a escolha dos núcleos explica boa parte do ganho observado nesse modo nesta máquina.

| Arquivo | Modo | Retorno (ms) | Até sincronizar (ms) | Variação | Pares |
|---|---|---:|---:|---:|---:|
| 1 GiB aleatório | Padrão | 228,96 → 192,71 | 232,38 → 196,34 | −15,5% | 3/3 |
| 1 GiB aleatório | Contínuo | 208,98 → 205,06 | 211,23 → 207,33 | −1,8% | 3/3 |

## Com a origem em memória

Em 1 GiB aleatório, o retorno do motor ficou **4,8% mais lento** e o tempo até sincronizar caiu 2,0%. Para quem recopia um arquivo já em cache, a melhoria perceptível pode ser pequena ou inexistente.

| Arquivo | Modo | Retorno (ms) | Até sincronizar (ms) | Variação | Pares |
|---|---|---:|---:|---:|---:|
| 320 MiB aleatórios | Padrão | 46,90 → 33,25 | 88,18 → 63,12 | −28,4% | 3/4 |
| 320 MiB aleatórios | Contínuo | 55,19 → 54,32 | 57,52 → 56,70 | −1,4% | 2/4 |
| 1 GiB aleatório | Padrão | 159,25 → 166,93 | 173,78 → 170,29 | −2,0% | 3/3 |
| 1 GiB compressível | Padrão | 184,91 → 154,51 | 205,34 → 179,27 | −12,7% | 3/3 |

## Controles fora dos critérios da otimização

Com a origem fora do cache, os arquivos abaixo do limiar e o lote com quatro executores continuaram pelo caminho anterior. As diferenças ficaram entre −2,6% e +2,7%.

| Entrada | Modo | Retorno (ms) | Até sincronizar (ms) | Variação | Pares |
|---|---|---:|---:|---:|---:|
| 96 MiB | Padrão | 25,91 → 26,94 | 38,35 → 39,37 | +2,7% | 1/3 |
| 96 MiB | Contínuo | 29,92 → 29,11 | 32,18 → 31,36 | −2,6% | 3/3 |
| 4 × 96 MiB | Padrão | 64,63 → 64,65 | 112,31 → 114,80 | +2,2% | 1/3 |
| 4 × 96 MiB | Contínuo | 72,23 → 70,30 | 81,57 → 79,67 | −2,3% | 3/3 |

## Como o GT Files copia

No Linux, o [copiador](../../../src/platform/linux/copier.rs) continua tentando a clonagem e a cópia nativa primeiro. Quando o kernel recusa a transferência entre volumes com `EXDEV`, a operação pode usar um [leitor em paralelo com o gravador](../../../src/platform/linux/copier/pipeline.rs). O novo ajuste requer um único arquivo, pelo menos duas vagas de execução, origem e destino locais reconhecidos e destino Btrfs confirmado pelo descritor aberto.

- Em cada trecho contínuo de pelo menos 256 MiB, dois buffers de 2 MiB substituem os três de 1 MiB. Para um arquivo denso, a área de dados passa de 3 para 4 MiB. O gravador mantém a ordem e o leitor pode adiantar o bloco seguinte.
- Durante esse trecho, as duas threads preferem os núcleos de desempenho disponíveis em CPUs híbridas. O GT Files respeita a máscara de CPU do sistema, restaura a afinidade ao terminar e aceita `GT_DISABLE_COPY_AFFINITY=1`.
- No modo padrão, a partir de 1 GiB contíguo, o GT Files consulta o contador de entrada em blocos da thread leitora após a primeira leitura. Um valor positivo sugere acesso ao disco. Nesse caso, ele pede ao Linux que comece a gravar os blocos de 2 MiB já copiados enquanto lê os seguintes. O contador é uma indicação aproximada e pode incluir outros acessos da thread.
- O modo padrão pode retornar antes de terminar a gravação. A gravação contínua mantém a espera por `sync_data` antes de publicar cada arquivo elegível. Se o sistema recusar a antecipação por falta de suporte, o GT Files deixa de pedi-la naquele trecho. Erros de E/S continuam interrompendo a cópia.

## Como reproduzir

A origem foi o Kingston KC3000 com ext4 em `/mnt/KC3000`. O destino foi o Samsung 9100 PRO 1 TB com Btrfs em `/var/tmp`, montado com `compress=zstd:1`, `ssd` e `noatime`. O computador usava um Intel Core i9-14900HX, Linux 7.3.9-1-cachyos e Rust 1.100.1. Foram usados somente arquivos sintéticos em diretórios temporários. A montagem e o cache global permaneceram inalterados.

A versão de referência já incluía o [ajuste para arquivos pequenos](copia-btrfs-2026-12-20.md). As duas versões do motor foram compiladas em diretórios isolados, sem a interface. A liberação explícita da trava na pré-leitura de lotes pequenos foi acrescentada depois da compilação do motor medido. Essa função fica inativa nos casos da tabela.

```bash
GT_NO_BUMP=1 CARGO_TARGET_DIR=target/medicao-grandes \
  cargo test --release --locked --no-default-features --test bench_release --no-run

# Defina BIN com o executável de teste gerado, SRC com a pasta de entrada,
# WORK com a pasta temporária no destino e CONTINUOUS com 0 ou 1.
GT_CASE=copy GT_BENCH_SRC="$SRC" GT_BENCH_WORK="$WORK" \
  GT_BENCH_CONTINUOUS="$CONTINUOUS" GT_BENCH_SCANNERS=32 GT_BENCH_WORKERS=8 \
  RAYON_NUM_THREADS=8 GT_BENCH_FLUSH=1 GT_VERIFY=1 \
  "$BIN" --ignored --exact release_comparison --nocapture
```

1. Crie uma pasta por cenário. Para os dados aleatórios, reinicie `random.Random(20261220)` do Python por cenário e grave blocos de `randbytes(1 << 20)`. Acrescente 17 bytes aleatórios nos arquivos isolados de 96 MiB, 1 GiB e 4 GiB para testar a última gravação parcial. Para os dados compressíveis, gere `randbytes(32768) * 32` a cada MiB. O lote contém quatro arquivos de 96 MiB exatos.
2. Sincronize a origem após a criação. Antes de cada rodada sem cache, aplique `POSIX_FADV_DONTNEED` apenas aos arquivos de entrada. Para o cenário com cache, leia-os por inteiro. Confira com `fincore` se há zero bytes residentes ou o tamanho total arredondado para páginas de 4 KiB, respectivamente.
3. Copie a pasta para um destino temporário novo a cada rodada. Alterne a ordem das versões a cada par. Os cenários de cada série foram embaralhados com semente 1220. As séries `main` e `gib` descartaram um par de aquecimento por modo. A série `cores` usou `taskset -c 0-15` para as duas versões.
4. O [teste](../../../tests/bench_release.rs) mede o tempo desde o inventário até o retorno do motor (`return_ms`) e, a partir do mesmo início, até enumerar, reabrir e sincronizar os arquivos copiados (`sync_ms`). No modo contínuo essa última sincronização é adicional. O teste não sincroniza o diretório pai. Os tempos representam a operação completa e dependem também do processador, do cache e da compressão.
5. Fora do cronômetro, valide os caminhos, tamanhos e SHA-256. No CSV, `disk_read` e `disk_written` são diferenças em bytes dos contadores globais dos respectivos dispositivos durante a execução inteira. Incluem outras atividades e a conferência dos arquivos, que pode reler a origem após a liberação de páginas em arquivos de 1 GiB ou mais.

## Verificações de integridade

- O teste adicional `large_btrfs_interruption_preserves_both_paths` usou o arquivo de 320 MiB nos dois modos, com e sem destino anterior. O cancelamento e a injeção de `ENOSPC` pelo callback de progresso preservaram os metadados da origem e o conteúdo do destino anterior, sem deixar arquivos parciais.
- Com instrumentação temporária, a versão nova pediu 512 antecipações em 1 GiB + 17 bytes sem cache, e zero com cache no modo padrão. Simular `EOPNOTSUPP` no primeiro pedido em modo contínuo desativou as chamadas seguintes. A cópia passou na verificação por SHA-256.
- A interface compilada em release, executada em Xvfb, copiou 1 GiB + 17 bytes no modo padrão, 320 MiB e um arquivo esparso de 512 MiB + 9 bytes no modo contínuo. A comparação byte a byte passou nos três casos. Origem e cópia do arquivo esparso usaram 524.304 blocos de 512 bytes cada.
