# GT Files · Novo teste da redução de 44,8% no Samsung

**20 de dezembro de 2026 · Versão 0.0.16 · [192 medições por rodada](reteste-gravacao-btrfs-2026-12-20.csv)**

**Com quatro arquivos de 96 MiB fora do cache, houve empate prático entre o piloto e a implementação atual.** O piloto levou 77,852 ms até sincronizar e a versão atual levou 77,936 ms. A diferença entre as medianas foi de 0,084 ms, ou 0,11%. Das 24 comparações diretas, o piloto ganhou 13 e a atual ganhou 11. Ambos foram mais rápidos que a referência sem antecipação em todas as 24 rodadas.

A redução de 44,8% veio de três pares de um ensaio exploratório. Naquela série, a referência demorou mais e o piloto demorou menos. Não há evidência de que substituir o caminho atual pelo piloto dê esse ganho. A recomendação é manter a implementação atual. O caso de 64 MiB merece avaliação separada.

## Como interpretar os 44,8%

O retorno mede o tempo do inventário até o motor publicar os arquivos e devolver o resultado. A sincronização inclui esse tempo e o trabalho de enumerar, reabrir e chamar `sync_data` em cada arquivo de destino, um de cada vez. As tabelas mostram medianas. Uma redução percentual compara duas medianas da mesma série.

| Ensaio de 4 × 96 MiB, origem fora do cache | Referência até sincronizar | Ajuste até sincronizar | Redução | Pares |
|---|---:|---:|---:|---:|
| Piloto histórico, valores arredondados | 134,29 ms | 74,19 ms | 44,8% | 3 |
| [Última bateria publicada](lotes-grandes-btrfs-2026-12-20.md), versão atual | 112,18 ms | 78,74 ms | 29,8% | 4 |
| Novo teste do piloto | 112,936 ms | 77,852 ms | **31,07%** | 24 |
| Novo teste da versão atual | 112,936 ms | 77,936 ms | **30,99%** | 24 |

As duas últimas linhas usam exatamente as mesmas 24 medições da referência. Os 44,8% históricos foram calculados em relação à versão sem antecipação. O CSV temporário daquela exploração e seus binários não estavam mais disponíveis. A reconstrução usa a lógica e os parâmetros registrados, com o mesmo teste de integridade da implementação atual. O resultado histórico é apresentado apenas para contexto.

## Lote principal

| Lógica | Retorno | Até sincronizar | Percentil 90 até sincronizar | Taxa efetiva¹ |
|---|---:|---:|---:|---:|
| Referência sem antecipação | 65,420 ms | 112,936 ms | 118,791 ms | 3,57 GB/s |
| Piloto, antecipação fixa | 66,244 ms | 77,852 ms | 80,146 ms | 5,17 GB/s |
| Atual, antecipação adaptativa | 66,232 ms | 77,936 ms | 79,055 ms | 5,17 GB/s |

¹ Tamanho lógico do lote de 402.653.286 bytes dividido pela mediana até sincronizar. O percentil 90 usa o 22º tempo em ordem crescente entre 24 observações. Esses números descrevem uma cópia curta, sem estimar a taxa sustentada do SSD.

Na primeira série de 12 rodadas, o piloto terminou em 78,002 ms e a atual em 78,324 ms. Na segunda, a ordem se inverteu, com 77,846 ms no piloto e 77,220 ms na atual. A mediana das diferenças dentro de cada par, calculada como piloto menos atual, foi de −0,005 ms. Os 50% centrais dessas diferenças ficaram entre −0,452 e +0,592 ms. O ganho até sincronizar nas duas implementações veio principalmente da diminuição da gravação pendente após o retorno.

## Onde as estratégias se diferenciam

Em cada coluna de tempo, o primeiro valor é da **implementação atual** e o segundo é do **piloto**. A coluna de variação mostra quanto o piloto alterou o tempo até sincronizar. A última coluna conta quantas vezes o piloto terminou essa etapa primeiro.

| Lote | Origem | Retorno em ms, atual → piloto | Até sincronizar em ms, atual → piloto | Variação | Vitórias do piloto |
|---|---|---:|---:|---:|---:|
| 4 × 96 MiB | Fora do cache | 66,232 → 66,244 | 77,936 → 77,852 | −0,11% | 13/24 |
| 4 × 96 MiB | Dois em cache | 45,296 → 46,275 | 74,948 → 57,803 | −22,88% | 6/6 |
| 4 × 96 MiB | Todos em cache | 19,365 → 36,034 | 66,423 → 50,013 | −24,70% | 12/12 |
| 4 × 64 MiB | Fora do cache | 46,174 → 46,711 | 82,852 → 58,360 | −29,56% | 6/6 |
| 4 × 64 MiB | Fora do cache, repetição | 46,917 → 47,494 | 82,128 → 59,302 | −27,79% | 12/12 |
| 4 × 64 MiB | Todos em cache | 13,696 → 23,731 | 49,252 → 35,928 | −27,05% | 6/6 |
| 4 × 320 MiB | Fora do cache | 202,373 → 200,159 | 215,639 → 213,968 | −0,78% | 4/6 |

- **Em memória**, o piloto antecipou trabalho que a versão atual deixa para o sistema. Com 4 × 96 MiB, o tempo até sincronizar caiu 16,41 ms, mas o retorno aumentou 16,67 ms, ou 86,1%. A versão atual retornou primeiro nas 12 comparações.
- **Com 64 MiB por arquivo**, o lote não alcança o limiar atual de 96 MiB. O piloto reduziu o tempo até sincronizar em ambas as séries fora do cache. O aumento do tempo de retorno foi inferior a 1 ms nas duas medianas. O ensaio preliminar anterior havia observado aumento de cerca de 8 ms. Os resultados justificam separar a análise desse limiar da decisão sobre arquivos em cache.
- **Com 320 MiB por arquivo**, a diferença até sincronizar ficou abaixo de 1%. Foram seis pares.

## Verificação das chamadas ao Linux

Em dez cópias separadas, uma biblioteca temporária de instrumentação contou as chamadas de `sendfile` e `sync_file_range`. A instrumentação foi retirada das 192 medições cronometradas. Cada pedido de escrita registrado usou 4 MiB e a opção `SYNC_FILE_RANGE_WRITE`.

| Lote e cache | Chamadas de sendfile por versão | Pedidos na referência | Pedidos no piloto | Pedidos na atual |
|---|---:|---:|---:|---:|
| 4 × 96 MiB fora do cache | 99 | 0 | 95 | 95 |
| 4 × 96 MiB em memória | 99 | 0 | 95 | 0 |
| 4 × 96 MiB, dois em memória | 99 | — | 95 | 48 |
| 4 × 64 MiB fora do cache | 67 | — | 63 | 0 |

O [copiador atual](../../../src/platform/linux/copier.rs) compara o contador de entrada em blocos da thread antes e depois do primeiro bloco. Com a origem fora do cache e o lote elegível, as duas versões emitiram os mesmos pedidos. Os trechos finais ficam fora da antecipação. O travessão indica que a referência não foi instrumentada naquele cenário.

## Como reproduzir

1. Use o Kingston KC3000 em ext4 como origem e o Samsung 9100 PRO em Btrfs como destino. Este teste usou `/mnt/KC3000` e `/var/tmp`, com `compress=zstd:1`, `ssd` e `noatime` no Samsung, Core i9-14900HX, Linux 7.3.9-1-cachyos e Rust 1.100.1. Nenhuma configuração do aplicativo ou montagem foi alterada.
2. Gere quatro arquivos por pasta. Reinicie `random.Random(20261220)` do Python por pasta e mantenha o mesmo gerador entre os quatro arquivos. Para cada índice de 0 a 3, escreva 96, 64 ou 320 blocos de `randbytes(1 << 20)` e mais `randbytes(17 * índice)`. Sincronize a origem. As caudas de 0, 17, 34 e 51 bytes exercitam blocos incompletos.
3. Compile o [mesmo teste](../../../tests/bench_release.rs) em release sem interface, numa cópia isolada do projeto. A versão `current` é a árvore de trabalho do início do teste. Para `base`, restaure a regra anterior para lotes, sem leitores auxiliares e sem antecipação no modo padrão após `EXDEV`. Para `pilot`, parta dessa referência, use `sendfile` de até 4 MiB e inicie a antecipação em cada trecho, com passo de 4.194.304 bytes, ignorando a sonda de cache. O piloto reproduz `probe:s4096` com `PROBE_STEP=4194304` na compilação experimental. Essa variável existe somente no protótipo. Não foram usados leitores extras nem pedidos adicionais de leitura. As três variantes usaram o modo padrão.
4. Antes de cada execução, aplique `POSIX_FADV_DONTNEED` somente aos arquivos sintéticos que devem ficar fora do cache ou leia os arquivos para colocá-los em memória. Em `mixed`, apenas os índices 0 e 2 estavam em cache. Confira com `fincore` os bytes residentes, arredondados por página de 4 KiB. Os metadados podem continuar em memória.
5. Use as seis permutações das três versões duas vezes em cada série de 12 rodadas. Com duas versões, use as duas ordens três vezes. Embaralhe a ordem das permutações e alterne a posição das versões conforme o CSV. Houve uma pausa de 45 ms após cada execução. O teste usa um diretório temporário novo no destino, enumera e sincroniza em série os arquivos publicados e verifica o conteúdo por SHA-256 depois dos dois tempos. A sincronização não inclui o diretório pai.

```bash
GT_NO_BUMP=1 cargo test --release --locked --no-default-features --test bench_release --no-run

# BIN aponta para o teste compilado. SRC e WORK são as pastas temporárias nos SSDs.
GT_CASE=copy GT_BENCH_SRC="$SRC" GT_BENCH_WORK="$WORK" \
  GT_BENCH_SCANNERS=32 GT_BENCH_WORKERS=8 GT_BENCH_CONTINUOUS=0 \
  GT_BENCH_SELECTION=0 GT_BENCH_FLUSH=1 RAYON_NUM_THREADS=8 GT_VERIFY=1 \
  "$BIN" --ignored --exact release_comparison --nocapture
```

No CSV, `series` e `block` formam a chave de cada rodada. `position` indica a ordem da versão. As séries `cold-a` e `cold-b` cercam a série `warm` de 96 MiB. Os controles de 64 MiB são `small`, `small-b` e `small-warm`. A série `large` usa 320 MiB por arquivo. `return_ms` e `sync_ms` medem desde o mesmo início. `disk_read` e `disk_written` são contadores globais em bytes e incluem a validação e outras atividades do sistema. As 192 medições somaram 768 arquivos e 75 GiB lógicos, com quatro executores em todas as cópias. Todos os conteúdos conferiram.
