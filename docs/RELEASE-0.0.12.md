# GT Files 0.0.12 — investigação de desempenho

13 de dezembro de 2026 · Linux x86-64 · Intel Core i9-14900HX · Btrfs

## Por que a comparação anterior mudou tanto?

O teste anterior mediu 0,310 ms por quadro na 0.0.10 e 0,510 ms na 0.0.11. O código usava o relógio monotônico para medir o trabalho da interface, sem registrar em qual núcleo a tarefa rodava. No i9, núcleos de desempenho e de eficiência executam a mesma carga em tempos diferentes.

Repeti a medição com os mesmos executáveis de teste, fixando um núcleo por vez. Cada célula é a mediana de duas execuções, em ordem 10, 11, 11, 10. A amostra é pequena e serve para investigar a causa.

| Núcleo lógico | 0.0.10 | 0.0.11 |
|---|---:|---:|
| CPU 4 • desempenho | 0,338 ms | 0,310 ms |
| CPU 20 • eficiência | 0,553 ms | 0,522 ms |

Trocar de núcleo com o mesmo binário reproduziu a diferença de cerca de 0,2 ms. É uma explicação plausível para os dois grupos de tempos. Faltam registros dos núcleos da primeira medição para atribuir a causa com certeza. As novas medições fixam a afinidade somente no teste do painel. O aplicativo continua com todos os núcleos disponíveis.

Na cópia, a mediana anterior aumentou de 1,495 s para 1,752 s. Em um novo controle de oito rodadas alternadas, caiu de 1,895 s para 1,518 s. A 0.0.11 ficou à frente em sete das oito rodadas. Na mesma versão, os tempos variaram de 1,250 s a 2,079 s. Os fontes dos motores de cópia e busca são iguais nas duas versões. O teste envolve criação de arquivos e metadados no mesmo volume Btrfs com possibilidade de reflink. Não isolamos uma causa específica no sistema de arquivos. Os números não sustentam a hipótese de uma perda permanente de 17,2%.

## O que mudou na 0.0.12

O painel envia os trechos de texto diretamente para o egui. Isso elimina o vetor temporário e a cópia de cada trecho para uma string separada no caminho de exibição. A reserva inicial de memória depende do limite de texto visível e de até oito ocorrências estimadas. A linha continua mostrando todas as ocorrências dentro da janela de 2.048 bytes. Um teste cobre caracteres acentuados, sobreposição de destaques e reticências. As rotinas de cópia e busca permaneceram iguais para facilitar a comparação.

## Comparação com a ordem equilibrada

![Tempos por operação](benchmark/v0.0.12/tempos.png)

| Operação | 0.0.10 | 0.0.11 | 0.0.12 | Variação da 0.0.11 para a 0.0.12 |
|---|---:|---:|---:|---:|
| Busca literal | 72,96 ms | 73,78 ms | 73,23 ms | -0,7% |
| Painel de resultados | 0,318 ms | 0,315 ms | 0,312 ms | -1,1% |
| Cópia de 3,61 GB | 1309,2 ms | 1591,2 ms | 1684,4 ms | +5,9% |

A variação mede o tempo. Valores negativos representam menos tempo. Os percentuais usam as medianas antes do arredondamento. As diferenças pequenas devem ser avaliadas junto com a dispersão dos pontos.

- A rodada zero serviu para aquecimento. As seis seguintes cobrem as seis ordens possíveis das três versões. Cada versão ocupa cada posição duas vezes por operação.
- Busca literal por `cod-estabel` sem índice em 123.966 arquivos. A assinatura dos caminhos, linhas e destaques foi idêntica, com 2.630 arquivos encontrados e 9.902 linhas.
- O painel usa a pesquisa `no-undo` com 94.766 arquivos e 1.997.187 linhas. Cada execução mede dez quadros depois de dois de aquecimento em um painel de 1500 × 480. Inclui a construção e a tesselação do egui em quatro padrões de posição. Exclui GPU, composição da janela e latência do mouse. O processo do teste de interface ficou na CPU 4. A 0.0.12 registrou a CPU ao final de cada quadro.
- A busca e a cópia usaram afinidade normal. A cópia gravou 3.612.101.379 bytes em diretórios temporários fora da origem, com limite automático de quatro trabalhadores no mesmo volume Btrfs. As cópias de aquecimento tiveram todos os arquivos verificados por SHA-256. A lista, os tamanhos, os modos e as datas de modificação dos arquivos originais permaneceram iguais.
- As medições usam executáveis de teste otimizados para a máquina local. O pacote Linux usa x86-64 genérico. O executável para Windows foi compilado com MinGW-w64 e não foi testado em uma sessão Windows.

[Rodadas principais](benchmark/v0.0.12/medicoes.csv) · [Controle de cópia e busca](benchmark/v0.0.12/controle.csv) · [Amostras por núcleo](benchmark/v0.0.12/nucleos.csv)

## Como repetir no Linux

Use um diretório de trabalho existente e fora da pasta de origem. Escolha a mesma CPU lógica disponível em todas as versões. O exemplo fixa a CPU 4 apenas na medição da interface. Execute em cada árvore de fontes, alternando a ordem das versões. Para medir, retire `GT_VERIFY=1` após o aquecimento. Essa verificação ocorre fora da região cronometrada.

```bash
export GT_NO_BUMP=1
export GT_BENCH_SRC=/caminho/da/origem
export GT_BENCH_WORK=/caminho/temporario
unset GT_INDEX
cargo test --release --locked --lib --test bench_release --no-run
GT_CASE=literal cargo test --release --locked --test bench_release -- --ignored --nocapture
taskset -c 4 cargo test --release --locked --lib bench_list -- --ignored --nocapture
GT_VERIFY=1 GT_CASE=copy cargo test --release --locked --test bench_release -- --ignored --nocapture
```
