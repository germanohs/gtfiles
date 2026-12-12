# GT Files 0.0.7 e 0.0.6 no Linux

12 de dezembro de 2026 · Core i9-14900HX · 32 processadores lógicos · Btrfs · compilação Rust Release com CPU nativa.

![Comparativo de tempos](tempos.svg)

## Tempos do motor

| Operação | 0.0.6 (ms) | 0.0.7 (ms) | Redução do tempo | Aceleração |
|---|---:|---:|---:|---:|
| Nome • *.p | 23,89 | 12,60 | 47,3% | 1,90× |
| Texto • UTF-8 e Windows-1252 | 228,86 | 221,87 | 3,1% | 1,03× |
| Texto • detecção automática | 90,83 | 76,04 | 16,3% | 1,19× |
| Texto • termo ausente | 90,75 | 77,67 | 14,4% | 1,17× |
| Expressão regular | 62,21 | 54,82 | 11,9% | 1,13× |
| Cópia • mesmo volume Btrfs | 1.739,83 | 1.708,92 | 1,8% | 1,02× |
| Listagem • 60 mil arquivos | 20,89 | 19,05 | 8,8% | 1,10× |
| Busca • 8 arquivos de 64 MiB | 63,57 | 17,95 | 71,8% | 3,54× |
| Cópia • 512 MiB para tmpfs | 178,45 | 174,65 | 2,1% | 1,02× |

A redução é 100 × (1 − novo/antigo). Valores negativos indicam aumento de tempo. A aceleração é antigo/novo. Mudanças pequenas podem ser variação entre rodadas. Consulte [as medições individuais](rodadas.csv).

## Índice opcional de trigramas

A primeira pesquisa com construção do índice levou 614,83 ms. O cache ocupou 113,1 MiB. A opção fica desativada por padrão. Todos os tempos com índice pronto incluem a abertura do índice e a conferência dos metadados em um processo novo.

| Termo | 0.0.7 direta (ms) | 0.0.7 com índice pronto (ms) | Redução na 0.0.7 |
|---|---:|---:|---:|
| Texto • UTF-8 e Windows-1252 | 221,87 | 207,12 | 6,6% |
| Texto • detecção automática | 76,04 | 49,31 | 35,2% |
| Texto • termo ausente | 77,67 | 42,08 | 45,8% |

## Método e limites

O programa de medição em [bench_release.rs](../../../tests/bench_release.rs) foi compilado nas duas versões com `GT_NO_BUMP=1 cargo test --offline --locked --release --no-default-features --test bench_release --no-run`. Para a versão 0.0.6, remova a inicialização de `use_index` do teste. Informe `GT_BENCH_SRC` e um diretório externo existente em `GT_BENCH_WORK`. Execute o teste ignorado com `--ignored --nocapture`. A variável `GT_CASE` escolhe o cenário conforme o CSV. Defina `GT_INDEX=1` apenas para o índice em 0.0.7.

- Cada execução abriu um processo novo. O cronômetro cobre a chamada do motor, sem renderização, hash dos resultados ou remoção do destino de teste. Sem limpeza do cache do sistema. Sete rodadas por cenário e versão, cinco na cópia de Fontes. A ordem das versões foi alternada. O índice foi testado depois das buscas diretas de cada par.
- A pasta Fontes continha 123.966 arquivos e 3.612.101.379 bytes. Pesquisa recursiva com ocultos incluídos, 32 leitores solicitados, sem diferenciação de caixa. O termo cod-estabel retornou 18.298 arquivos e 176.824 linhas com fallback para Windows-1252, o padrão da interface. A detecção automática estrita retornou 2.630 arquivos e 9.902 linhas. A regex retornou 37 arquivos e 70 linhas. Os modos e padrões constam no teste.
- A conferência comparou totais e um resumo determinístico dos caminhos, números de linha, prévias e intervalos de destaque, depois de ordenar os caminhos. Os testes com índice tiveram de reproduzir os resultados sem índice. A contagem de ignorados abrange binários e textos incompatíveis com a codificação.
- A cópia de Fontes usou 32 scanners e oito workers solicitados, com limite interno de quatro no mesmo Btrfs. O resultado confere erros, itens e bytes lógicos. Reflink permite compartilhar blocos. Os tempos não medem gravação física entre SSDs nem incluem sincronização forçada com a mídia.
- A pasta plana tinha 60 mil arquivos vazios. A busca sintética leu oito arquivos de 64 MiB com texto semelhante a ABL e termo ausente. A cópia de um arquivo de 512 MiB concatenou os oito conteúdos e usou destino temporário em memória (tmpfs). A pasta original foi usada apenas para leitura.

Em uma cópia adicional fora das medições, o teste com `GT_VERIFY=1` comparou todos os 123.966 arquivos da origem e do destino com SHA-256, sem divergências. Os caminhos relativos, tamanhos e horários de modificação da origem coincidiram antes e depois dos testes.
