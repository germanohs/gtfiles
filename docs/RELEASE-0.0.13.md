# GT Files 0.0.13 — cópia e busca paralela

13 de dezembro de 2026 · Linux · Intel Core i9-14900HX · 32 CPUs lógicas · Samsung 9100 PRO 1 TB · Btrfs

## O que mudou

Na cópia de 123.966 arquivos no mesmo volume Btrfs, a taxa mediana passou de cerca de 88.445 para 104.545 arquivos por segundo. O tempo caiu 15,4% e a taxa aumentou 18,2%. A diferença mais importante para quem usa o programa foi a regularidade. A operação mais demorada da 0.0.13 levou 1,243 s, enquanto a da 0.0.12 levou 1,938 s.

![Comparação das medianas e das oito rodadas](benchmark/v0.0.13/tempos.png)

| Operação | 0.0.12 | 0.0.13 | Variação de tempo | Rodadas mais rápidas na 0.0.13 |
|---|---:|---:|---:|---:|
| Cópia de 123.966 arquivos | 1.401,61 ms | 1.185,77 ms | -15,4% | 7/8 |
| Busca por “no-undo” | 267,62 ms | 260,67 ms | -2,6% | 4/8 |
| “cod-estabel” · UTF-8 ou Latin-1 | 222,80 ms | 203,06 ms | -8,9% | 5/8 |
| “cod-estabel” · modo automático estrito | 73,93 ms | 72,89 ms | -1,4% | 5/8 |

A busca por `no-undo` teve uma pequena queda na mediana, com variação importante entre rodadas. Em duas rodadas de `no-undo`, a versão nova passou de 350 ms. Uma vantagem consistente nessa consulta ainda precisa ser demonstrada.

- **Cópia.** A partir de 4.096 arquivos, em cópias paralelas no mesmo volume Btrfs, cada trabalhador tenta usar os núcleos de desempenho disponíveis. O Linux informa a lista pelo arquivo `cpu_core/cpus`. A seleção respeita a afinidade herdada. Se a topologia estiver indisponível ou houver poucas CPUs permitidas, vale a seleção original. A preferência termina junto com a tarefa. Para desativá-la, use `GT_DISABLE_COPY_AFFINITY=1 ./GTFiles`.
- **Busca.** Cada leitor acumula seus resultados localmente e o serviço os reúne no final. Os limites globais de memória de prévias e de resultados continuam ativos. O leitor cria o nome para exibição só quando há uma correspondência. Em linhas curtas, a prévia aproveita a posição da primeira ocorrência e procura as próximas a partir dali.
- **Compatibilidade.** As alterações de busca valem para Linux e Windows. A escolha de núcleos de cópia é específica para Linux. A versão Windows x64 foi compilada com MinGW-w64 e não foi executada em uma sessão Windows.

## Paralelismo de busca

Medianas de uma série independente com três rodadas por configuração da 0.0.13. A varredura de diretórios usa até 16 threads adicionais e a fila de arquivos tem capacidade limitada. Há 24 núcleos físicos e 32 CPUs lógicas nessa máquina.

| Leitores | cod-estabel | no-undo |
|---:|---:|---:|
| 4 | 247,93 ms | 1.101,00 ms |
| 8 | 117,93 ms | 565,20 ms |
| 16 | 81,69 ms | 312,68 ms |
| 24 | 74,26 ms | 236,19 ms |
| 32 | 78,49 ms | 266,46 ms |
| 48 | 78,20 ms | 258,87 ms |
| 64 | 82,14 ms | 270,23 ms |

O melhor ponto desta série foi 24 leitores para ambas as consultas. Para a pasta avaliada, vale começar com 24 em **Pesquisa → Datas e threads**. A configuração continua livre e o padrão segue a quantidade de CPUs lógicas disponíveis, até o limite do aplicativo. Acrescentar leitores acima de 32 testa a sobreposição de esperas de entrada e saída.

## Cópia e escolha de núcleos

Um executável experimental da 0.0.12 permitiu variar o limite de trabalhadores da cópia. Duas rodadas por configuração, com ordem invertida. Com o processo inteiro limitado aos núcleos de desempenho, quatro trabalhadores deram a melhor mediana entre os valores testados. Na versão distribuída a preferência afeta somente os trabalhadores de cópia.

| Trabalhadores | CPUs disponíveis | Mediana em ms |
|---:|---|---:|
| 4 | Todas | 1.879,94 |
| 8 | Todas | 1.858,31 |
| 16 | Todas | 1.846,64 |
| 32 | Todas | 2.028,85 |
| 2 | Desempenho | 1.322,39 |
| 3 | Desempenho | 1.175,69 |
| 4 | Desempenho | 1.169,17 |
| 5 | Desempenho | 1.192,38 |
| 6 | Desempenho | 1.181,77 |
| 8 | Desempenho | 1.202,32 |

O benchmark principal solicitou 32 threads para inventário e oito para cópia. Para esta carga no mesmo volume Btrfs, o programa limita a cópia a quatro. Criar os arquivos, conferir as origens, preservar os atributos e publicar cada destino exige trabalho de metadados. A clonagem por referência pode evitar a transferência física dos 3.612.101.379 bytes lógicos. A conclusão da operação mede a entrega dos arquivos ao sistema e exclui a limpeza dos temporários e a sincronização posterior do disco.

## Leitura direta do SSD

O fio 3.43 leu um arquivo temporário de 2 GiB, fora dos fontes, com libaio e leitura direta. Foram duas rodadas em ordem inversa, com um segundo de aquecimento e três de medição em cada configuração. Cada linha representa a mediana de duas execuções de leitura aleatória de blocos de 4 KiB. O p99 mede a latência de conclusão de 99% das operações. São resultados sintéticos da máquina nesta sessão, separados dos tempos do GT Files.

| Leitores | Fila por leitor | IOPS de leitura 4 KiB | MiB/s | p99 por rodada (µs) |
|---:|---:|---:|---:|---:|
| 1 | 1 | 24.084 | 94,0 | 76,3 / 62,2 |
| 4 | 16 | 550.370 | 2.149,9 | 185,3 / 187,4 |
| 8 | 16 | 629.883 | 2.460,6 | 276,5 / 272,4 |
| 16 | 16 | 659.240 | 2.575,5 | 436,2 / 864,3 |
| 32 | 16 | 667.297 | 2.607,2 | 5.734,4 / 5.931,0 |

Leitura sequencial direta em blocos de 1 MiB, com quatro leitores e fila de oito por leitor, atingiu 13.549,5 MiB/s na mediana.

![Leitura aleatória e latência por profundidade de fila](benchmark/v0.0.13/iops.png)

De 16 para 32 leitores com fila 16, os IOPS aumentaram 1,2%, mas a média dos dois p99 passou de 650 µs para 5.833 µs. Essa combinação de alta concorrência e filas longas tem um custo de latência que importa em uma interface interativa.

Os contadores de dispositivo registrados nos ensaios de cópia abrangem o NVMe inteiro, inclusive outros processos e gravações atrasadas. Uma cópia por reflink pode concluir dezenas de milhares de arquivos por segundo com poucas operações físicas no intervalo. Para essa carga, a meta é terminar a operação com integridade e baixa latência.

## Referências externas

Após os testes do GT Files, fiz uma rodada de aquecimento e quatro medições por comando. Os tempos incluem a inicialização dos comandos externos. O teste do GT Files mede o serviço interno. Os resultados abaixo são referências locais com tarefas diferentes.

- GNU coreutils 9.12, `cp -a --reflink=auto`, mediana de 1,592 s para os mesmos 123.966 arquivos e 3.612.101.379 bytes. A preservação de metadados e a publicação de arquivos têm regras diferentes entre os programas.
- ripgrep 16.0.0, `rg --no-config -j 32 --no-ignore -i -F -c -I`, com `--hidden` na busca por `cod-estabel`. A mediana foi de 73,80 ms para `cod-estabel` e 174,34 ms para `no-undo`. O ripgrep apenas contou as linhas. O GT Files também gerou prévias com destaques e coletou metadados.
- Para `no-undo`, o ripgrep contou 81 linhas adicionais em 11 arquivos de extensão DOC e um GIF. Excluindo essas extensões filtradas pelo GT Files, os totais coincidem.
- Para `cod-estabel`, o ripgrep contou 176.893 linhas em 18.308 arquivos. Descontando 97 linhas de dez arquivos DOC e contando também as quebras CR isoladas, obtêm-se 176.824 linhas em 18.298 arquivos. A diferença de 28 linhas por CR foi verificada separadamente nos arquivos. O resultado coincide com o modo flexível do GT Files, padrão na interface.

Na pasta Datasul, prefira **Auto (UTF-8 → ISO-8859-1)**. O modo automático estrito descarta muitos arquivos com bytes incompatíveis com UTF-8 e por isso termina antes. A medição flexível usou oito pares adicionais de rodadas, com a mesma ordem alternada. As duas versões do GT Files retornaram os mesmos resultados em cada modo. Nenhuma dessas comparações permite estabelecer um recorde mundial.

## Método e integridade

A comparação principal alternou os dois binários de teste compilados em release para a CPU local. Uma rodada de aquecimento ficou fora das oito medições por versão. Foram usados 32 leitores e a busca direta sem índice. O pacote Linux distribuído usa x86-64 genérico. A busca cronometra o serviço até a entrega dos resultados, excluindo desenho da tela e conferência posterior.

- `cod-estabel` examinou 123.966 arquivos e retornou 2.630 arquivos e 9.902 linhas.
- `no-undo` usou o padrão `*.*`, ocultos desativados e detecção UTF-8 com alternativa Latin-1. Examinou 123.901 arquivos e retornou 94.766 arquivos e 1.997.187 linhas.
- Contagens e assinaturas dos caminhos, linhas de prévia e destaques coincidiram entre versões. As cópias de aquecimento do GT Files foram verificadas com SHA-256. A lista de arquivos da origem com tamanhos, modos e datas de modificação permaneceu idêntica. Todos os destinos eram temporários e externos à pasta de origem.
- No teste ignorado `release_comparison`, use `GT_CASE=literal`, `GT_CASE=frequent`, `GT_CASE=flex` ou `GT_CASE=copy`. Defina `GT_BENCH_SRC` e `GT_BENCH_WORK` com diretórios separados. A variável `GT_BENCH_WORKERS` controla o número de leitores. Execute `GT_NO_BUMP=1 cargo test --release --locked --test bench_release -- --ignored --nocapture`. Uma cópia com `GT_VERIFY=1` habilita a verificação fora do intervalo medido.

[Comparação principal](benchmark/v0.0.13/medicoes.csv) · [Busca flexível](benchmark/v0.0.13/flex.csv) · [Leitores](benchmark/v0.0.13/readers.csv) · [Trabalhadores](benchmark/v0.0.13/sweep.csv) · [Núcleos rápidos](benchmark/v0.0.13/tune.csv) · [IOPS](benchmark/v0.0.13/iops.csv) · [Referências](benchmark/v0.0.13/references.csv)
