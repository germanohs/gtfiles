# GT Files · Milhares de arquivos pequenos entre SSDs no Linux

**20 de dezembro de 2026 · Versão 0.0.16 · [Dados por rodada](arquivos-pequenos-ssd-2026-12-20.csv)**

Ao colar uma seleção de **4.096 arquivos de 4 KiB** com o perfil padrão, o motor levou **40,7% menos tempo do Samsung para o Kingston e 36,8% menos no sentido inverso**. A versão nova terminou antes nos 12 pares dessa seleção. Copiar a pasta que contém os mesmos arquivos teve um ganho menor e menos consistente. Já com 64 subpastas houve redução em todos os pares nos dois sentidos.

A comparação final inclui 280 cópias e 1.343.488 arquivos conferidos por SHA-256. As tabelas mostram medianas em milissegundos, da base para a nova versão. A variação compara as duas medianas. A coluna **Pares** conta quantas vezes a nova versão levou menos tempo que a base na mesma rodada. Percentuais negativos indicam menos tempo.

## Perfil padrão com dados fora do cache

A série `regular` usa 32 leitores de inventário e 8 executores de cópia, sem fixar CPUs externamente. São seis pares por cenário. Cada linha transfere 16 MiB. **Retorno** começa na chamada de cópia e inclui inventário, criação e publicação dos arquivos. A leitura da área de transferência e a atualização da tela ficam fora desse tempo. O Linux ainda pode ter dados por gravar.

| Conjunto | Sentido | Retorno (ms) | Variação | Pares |
|---|---|---:|---:|---:|
| Pasta única | Samsung → Kingston | 42,56 → 37,86 | −11,0% | 3/6 |
| Pasta única | Kingston → Samsung | 57,22 → 52,74 | −7,8% | 4/6 |
| 64 subpastas | Samsung → Kingston | 43,21 → 17,39 | −59,8% | 6/6 |
| 64 subpastas | Kingston → Samsung | 58,47 → 51,67 | −11,6% | 6/6 |
| Seleção avulsa | Samsung → Kingston | 48,26 → 28,60 | −40,7% | 6/6 |
| Seleção avulsa | Kingston → Samsung | 96,73 → 61,10 | −36,8% | 6/6 |

## Cópia e sincronização com dados fora do cache

A série `main` usa 4.096 arquivos e oito pares por cenário. A série `scale` tem quatro pares com 16.384 arquivos de 4 KiB, em 128 subpastas de 128 arquivos. Aqui o número de leitores foi limitado a oito e o conjunto de CPUs foi fixado. **Até sincronizar** inclui o retorno e uma etapa adicional que força a sincronização dos dados de cada arquivo.

| Conjunto | Sentido | Retorno (ms) | Variação | Pares | Até sincronizar (ms) | Variação | Pares |
|---|---|---:|---:|---:|---:|---:|---:|
| Pasta única | Samsung → Kingston | 34,20 → 26,25 | −23,3% | 8/8 | 378,96 → 360,66 | −4,8% | 6/8 |
| Pasta única | Kingston → Samsung | 56,14 → 49,87 | −11,2% | 6/8 | 530,82 → 594,19 | +11,9% | 3/8 |
| 64 subpastas | Samsung → Kingston | 36,86 → 16,10 | −56,3% | 8/8 | 380,88 → 364,91 | −4,2% | 6/8 |
| 64 subpastas | Kingston → Samsung | 58,57 → 45,83 | −21,8% | 7/8 | 608,49 → 673,71 | +10,7% | 5/8 |
| Seleção avulsa | Samsung → Kingston | 50,61 → 31,99 | −36,8% | 8/8 | 388,48 → 370,86 | −4,5% | 7/8 |
| Seleção avulsa | Kingston → Samsung | 95,48 → 54,19 | −43,2% | 8/8 | 701,34 → 570,22 | −18,7% | 5/8 |
| Tamanhos variados | Samsung → Kingston | 32,42 → 18,81 | −42,0% | 8/8 | 393,53 → 382,97 | −2,7% | 6/8 |
| Tamanhos variados | Kingston → Samsung | 58,02 → 60,39 | +4,1% | 2/8 | 655,61 → 643,20 | −1,9% | 4/8 |
| 128 subpastas | Samsung → Kingston | 210,34 → 55,40 | −73,7% | 4/4 | 1633,30 → 1509,69 | −7,6% | 4/4 |
| 128 subpastas | Kingston → Samsung | 211,47 → 208,07 | −1,6% | 3/4 | 496,47 → 559,02 | +12,6% | 2/4 |

O motor terminou antes em 55 dos 64 pares da série principal. Na seleção avulsa a vantagem continuou até a sincronização, com reduções medianas de 4,5% e 18,7%. Com o Samsung como destino, a sincronização da pasta única e das 64 subpastas levou 11,9% e 10,7% mais tempo pela mediana. A dispersão foi grande o suficiente para que, nas 64 subpastas, cinco dos oito pares individuais favorecessem a nova versão.

No conjunto de 16.384 arquivos, o tempo de retorno do Samsung para o Kingston caiu 73,7% e o tempo até sincronizar caiu 7,6%. Na volta, a diferença no retorno foi pequena e a mediana até sincronizar aumentou 12,6%. Tanto nesse caso quanto nos tamanhos variados com destino Btrfs, o motor manteve a estratégia de distribuição e leitura anterior. Não há evidência de ganho consistente nesses dois casos.

## Dados já residentes no cache

A série `warm` usa a mesma afinidade de CPU da série principal, quatro pares e apenas o tempo de retorno. O ganho mais consistente foi na seleção avulsa.

| Conjunto | Sentido | Retorno (ms) | Variação | Pares |
|---|---|---:|---:|---:|
| Pasta única | Samsung → Kingston | 19,39 → 19,48 | +0,5% | 2/4 |
| Pasta única | Kingston → Samsung | 40,50 → 35,52 | −12,3% | 3/4 |
| 64 subpastas | Samsung → Kingston | 9,75 → 8,72 | −10,5% | 4/4 |
| 64 subpastas | Kingston → Samsung | 33,73 → 33,65 | −0,2% | 1/4 |
| Seleção avulsa | Samsung → Kingston | 31,44 → 24,12 | −23,3% | 4/4 |
| Seleção avulsa | Kingston → Samsung | 49,47 → 43,16 | −12,8% | 4/4 |
| Tamanhos variados | Samsung → Kingston | 10,49 → 10,58 | +0,9% | 2/4 |
| Tamanhos variados | Kingston → Samsung | 35,49 → 34,56 | −2,6% | 3/4 |

## Conferência pela interface

O executável Linux em modo release foi testado em uma sessão X11 isolada com Xvfb. A cópia de 16.384 arquivos do Samsung para o Kingston concluiu sem erros e a comparação recursiva confirmou os conteúdos. No sentido inverso, o Colar recebeu 4.096 caminhos pela área de transferência do X11. Após cancelar o Desfazer, o segundo Ctrl+Z voltou a apresentar os 4.096 itens. A confirmação removeu todas as cópias do diretório de teste e a origem permaneceu idêntica ao conjunto de referência. Essas verificações funcionais ficaram fora das tabelas.

## O que mudou

O inventário confere uma vez os componentes da pasta comum a várias origens. Cada nome continua sujeito à verificação de conflito e à conferência antes da publicação. O Desfazer recebe os arquivos efetivamente criados. Conflitos tardios, mudanças da origem e a troca do destino por um link têm testes de regressão.

No Linux, a nova estratégia exige pelo menos 64 arquivos por executor, mais de um executor, nenhum arquivo acima de 64 KiB e pelo menos um com dados. São 512 arquivos com os oito executores do perfil padrão. A origem precisa estar em um só volume e o primeiro destino em outro volume local reconhecido. A detecção usa o sistema de arquivos e o identificador do volume. Não identifica diretamente o tipo físico do disco. Duas pontas Btrfs ficam de fora para preservar a clonagem entre subvolumes.

- Uma amostra de `ru_inblock` a cada 16 inícios de arquivo procura sinais de leitura do disco. Havendo leitura, o motor pede ao Linux que antecipe o conteúdo com `POSIX_FADV_WILLNEED`, com uma distância de 16 itens por executor. Leituras de metadados também podem ativar a dica. O descritor é liberado logo após o pedido e a cópia reabre e valida a origem.
- Em ext4, XFS e F2FS, cada executor recebe 16 itens contíguos para reaproveitar a pasta de destino aberta. O cancelamento continua sendo verificado a cada item. Dos três sistemas, só ext4 foi medido como destino.
- Em Btrfs, a fila continua entregando um arquivo por vez. Com 32 MiB ou mais de dados na operação, mantém também a política anterior de leitura. Esse limite aproveita o corte já usado para transferências grandes.

### Por que limitar a mudança em Btrfs

Na primeira tentativa com lotes de 16 para o Samsung, o tempo mediano até sincronizar aumentou 72,2% na pasta única e 52,0% com 16.384 arquivos. Repetindo separadamente, os aumentos foram 35,9% e 56,3%. Retirar os lotes e manter a leitura antecipada reduziu o tempo de retorno nas duas escalas, mas nos 16.384 arquivos a mediana até sincronizar ainda passou de 400,04 para 816,14 ms. Os resultados oscilaram com a carga do sistema. São indícios para limitar a mudança, sem atribuir toda a variação a um único fator.

As 84 linhas `pilot-*` do CSV registram esses ensaios com destino no Samsung. `batch16` usa lotes de 16 e `single` entrega um arquivo por vez sem o corte de 32 MiB. Essas linhas ficam fora das tabelas da versão final.

## Método de comparação

- CachyOS, Linux 7.3.9-1-cachyos, Intel Core i9-14900HX, Rust 1.100.1. Samsung 9100 PRO em Btrfs com compressão zstd nível 1 e Kingston KC3000 em ext4. A sigla `SK` indica Samsung → Kingston e `KS` o inverso.
- As duas compilações usam o mesmo [teste do motor](../../../tests/bench_release.rs). A base é o código após a [otimização anterior entre SSDs](copia-ssd-2026-12-20.md). Um aquecimento por versão e cenário ficou fora da contagem. A ordem das versões inverteu a cada par e a ordem dos cenários foi embaralhada. Cada cópia usou um diretório temporário novo.
- Os arquivos usam dados reproduzíveis. Para cada conjunto, Python `random.Random(20261220)` gerou `randbytes(n)` por arquivo, de `file00000.dat` em diante. As subpastas usam índices a partir de zero. Em `mix`, antes dos bytes, `choice` sorteou 512, 1.024, 4.096, 8.192, 16.384 ou 32.768 bytes por arquivo. O total foi 42.472.448 bytes em 64 subpastas.
- Antes de cada cópia a frio, foi usado `POSIX_FADV_DONTNEED` só nos arquivos de origem do ensaio. A quente, os arquivos foram lidos. O `fincore` confirmou a residência esperada nas duas situações. Os metadados podem continuar em cache. Btrfs também pode guardar conteúdo junto aos metadados. Os contadores de disco no CSV abrangem a verificação e outras atividades da máquina.
- Na seleção avulsa, a lista de caminhos foi montada e ordenada antes de medir. O teste exigiu uma entrada criada para cada arquivo selecionado. Todas as rodadas conferiram contadores, ausência de erros e SHA-256 de cada arquivo após a cronometragem.
- A máquina tinha outras cargas em execução. Os tempos incluem esperas do sistema e não representam limites dos SSDs. O teste de sincronização enumera, reabre e chama `sync_data` em paralelo para todos os arquivos depois da cópia. Esse custo adicional depende bastante do sistema de arquivos. Ele não faz parte da cópia normal desses arquivos e não inclui a sincronização explícita dos diretórios.

### Executar o teste

Exemplo para uma pasta de origem já preenchida e uma pasta de trabalho existente no outro SSD, fora da origem. O teste cria e remove apenas o seu subdiretório de trabalho. O comando mede uma rodada, sem preparar o cache.

```bash
GT_NO_BUMP=1 CARGO_TARGET_DIR=target/medicao-pequenos \
GT_BENCH_SRC=/caminho/origem GT_BENCH_WORK=/outro/volume/trabalho \
GT_CASE=copy GT_VERIFY=1 GT_BENCH_SCANNERS=32 GT_BENCH_WORKERS=8 \
RAYON_NUM_THREADS=32 cargo test --release --locked --no-default-features \
  --test bench_release -- --ignored --exact release_comparison --nocapture
```

Para uma seleção avulsa, use uma pasta sem subpastas e acrescente `GT_BENCH_SELECTION=1`. Para as séries controladas, foram usados oito leitores e `taskset -c 0,2,4,6,8,10,12,14` no executável de teste. A variável `GT_BENCH_FLUSH=parallel` foi usada nas séries `main`, `scale` e nos ensaios preliminares do CSV.
