# GT Files 0.0.10

O GT Files 0.0.10 está disponível para Windows e Linux x86-64. Extraia o pacote e abra `GTFiles.exe` no Windows ou `./GTFiles` no Linux. As medições abaixo usam uma compilação local otimizada para o i9-14900HX. O pacote Linux de distribuição usa o alvo x86-64 genérico.

## Bibliotecas

O Cargo.lock avança 24 pacotes em relação à 0.0.9. As dependências diretas atualizadas são crc32fast (1.5.5 → 1.5.6) e jiff (1.0.1 → 1.1.0). Entre as indiretas estão jiff-core, hashbrown, unicode-segmentation e zlib-rs.

Das 31 dependências diretas, 24 coincidem com a versão estável mais alta encontrada no índice local do Cargo em 12/12/2026. O ambiente de compilação não conseguiu resolver o endereço de download do crates.io.

| Dependência direta | Na 0.0.10 | Estável no índice local | Disponibilidade para compilação |
|---|---:|---:|---|
| jiff | 1.1.0 | 1.1.1 | O Cargo precisa resolver também jiff-static 1.1.1, ausente no cache. |
| sha2 (testes) | 0.11.1 | 0.11.3 | A versão 0.11.3 está ausente do cache. O índice marcou a intermediária 0.11.2 como retirada. |
| eframe | 0.37.0 | 0.38.0 | Fontes da nova versão ausentes do cache. |
| wgpu | 30.0.2 | 31.0.1 | Fontes da nova versão ausentes do cache. |
| tikv-jemallocator | 0.7.0 | 0.8.0 | Fontes da nova versão ausentes do cache. |
| windows | 0.62.2 | 0.101.0 | Fontes da nova versão ausentes do cache. |
| windows-sys | 0.61.2 | 0.101.0 | Fontes da nova versão ausentes do cache. |

A dependência indireta polling ficou em 3.11.0 para permitir a verificação do alvo Windows com os pacotes disponíveis. A 3.12.0 exigiria windows-sys 0.101.0.

## Medição

As duas versões foram compiladas em release com as mesmas opções e executadas no mesmo i9-14900HX, com a GUI habilitada. Cada operação teve uma rodada de aquecimento e seis rodadas cronometradas por versão, alternando a ordem das versões. A tabela usa a mediana das seis rodadas.

- A busca recursiva por `cod-estabel` usa a pasta Fontes e a varredura direta. O teste compara os arquivos, as linhas e os destaques por um hash dos resultados ordenados.
- A navegação pesquisa `no-undo` e visita quatro regiões da lista. O teste mede o processamento e a tesselação da interface em CPU. Cada amostra é a mediana de dez quadros, após dois de aquecimento. A latência do monitor e a composição pelo KDE ficam fora do cronômetro.
- A cópia cria uma pasta temporária no Btrfs do projeto e usa 32 threads de varredura e 8 de cópia. As rodadas de aquecimento conferem os arquivos por SHA-256 fora do intervalo medido. O tempo corresponde à operação do GT Files, com cache do sistema e os recursos de cópia do sistema de arquivos.

| Operação | 0.0.9 | 0.0.10 | Variação do tempo |
|---|---:|---:|---:|
| Busca literal | 73,27 ms | 68,92 ms | -5,9% |
| Rolagem por quadro | 0,343 ms | 0,300 ms | -12,7% |
| Cópia da pasta | 1224,78 ms | 1266,31 ms | +3,4% |

A variação representa a diferença percentual entre as medianas. Valores positivos indicam mais tempo. As medições incluem a rodada zero para conferência do aquecimento.

![Tempos por operação](benchmark/v0.0.10/tempos.png)

[Medições em milissegundos](benchmark/v0.0.10/medicoes.csv)

## Verificação

Os 78 testes ativos passaram no Linux. Sete ficaram fora da execução padrão. O alvo Windows x86-64 GNU passou pela verificação e pela compilação em release. A validação de execução ocorreu no Linux. As cópias de aquecimento passaram pela conferência SHA-256 dos 123.966 arquivos, e os caminhos, modos, tamanhos e datas de modificação da origem coincidiram antes e depois das medições.
