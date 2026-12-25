# GT Files · Cópia, Propriedades e Desfazer em 20/12/2026

O principal ganho apareceu ao copiar um arquivo pequeno para uma pasta que já continha muitos itens. Com 50 mil arquivos no destino, o tempo mediano entre o pedido na interface e a notificação de conclusão caiu de **49,5 para 10 ms**. A revisão foi mais rápida nos 20 pares desse cenário. Em uma pasta vazia, a diferença foi de meio milissegundo.

## Cópia pela interface

| Destino de um arquivo de 16 KiB | Versão anterior | Versão nova | Diferença |
|---|---:|---:|---:|
| Pasta vazia | 10 ms | 10,5 ms | +0,5 ms |
| Pasta com 50.000 arquivos | 49,5 ms | 10 ms | −39,5 ms |

O Desfazer usava duas listagens completas do destino para tentar identificar as cópias. Agora o motor registra os caminhos que publicou. A verificação de conflitos e a transferência rodam na mesma tarefa em segundo plano. Só a necessidade de uma escolha do usuário interrompe o fluxo normal.

O [CSV da interface](copia-interface-2026-12-20.csv) contém as séries comparativas e uma etapa intermediária.

- Para cada destino, as séries `final` e `repeat` somam 20 pares entre o executável da revisão anterior (`prev`) e o novo (`final`). A ordem alternou por par, com o primeiro par de aquecimento descartado em cada série. Os tempos na pasta cheia variaram entre 45 e 114 ms na anterior e entre 9 e 25 ms na nova. Na pasta vazia os intervalos foram de 9 a 16 ms e de 9 a 15 ms, respectivamente.
- Na série exploratória `inter`, uma tarefa separada para consultar o destino exigia mais um quadro da interface para iniciar a cópia. Em dez pares, isso aumentou de 9 para 18 ms a mediana com a pasta vazia. O problema motivou a junção das etapas. As medianas da tabela usam apenas as duas séries finais.
- O [cenário de automação](../../../src/gui/app/automation.rs) usa `GT_SCENE=copy`, `GT_COPY_SRC`, `GT_COPY_DST` e `GT_SCREENSHOT` no executável de release em Xvfb, com desenho por software e CPUs 20 a 27. A janela exibia outra pasta vazia. A origem e o destino ficavam em `tmpfs`. As execuções alternaram entre aplicativos recém-abertos. Cada cópia foi comparada byte a byte com a origem e removida antes da próxima execução.
- `total_ms` mede o intervalo da chamada de importação até o quadro que reconhece a conclusão. A leitura da área de transferência e a captura da tela ficam fora do intervalo. O campo `motor_ms` tem resolução de milissegundos inteiros. Uma operação inferior a 1 ms aparece como zero. A taxa de quadros e a carga do ambiente gráfico influenciam esses tempos.

## Motor de cópia

O teste repetiu a comparação em memória da [revisão anterior](refatoracao-2026-12-20.md) e acrescentou três cargas entre SSDs NVMe distintos. Os tempos abaixo são medianas em milissegundos. A variação compara a versão nova à que já incluía a refatoração. A base original aparece para conferir a diferença de 2,1% observada na primeira revisão.

| Conclusão da cópia | Base c0e78335 | Anterior | Nova | Variação |
|---|---:|---:|---:|---:|
| RAM · 38.400 arquivos, 187.084.640 bytes | 58,49 | 57,91 | 57,40 | −0,9% |
| SSDs · 8.192 arquivos de 4 KiB | 18,64 | 18,59 | 18,07 | −2,8% |
| SSDs · 64 arquivos de 2 MiB | 7,00 | 6,69 | 6,49 | −3,1% |
| SSDs · 1 arquivo de 256 MiB | 32,54 | 32,35 | 32,57 | +0,7% |

O sistema operacional pode manter dados em cache depois que o motor publica os arquivos. O [teste de release](../../../tests/bench_release.rs) também mede quanto tempo transcorreu desde a partida até percorrer o destino e chamar `sync_data` sequencialmente em cada arquivo. Esse segundo tempo inclui a cópia e o custo da própria verificação de gravação. O custo de 8.192 sincronizações individuais domina o primeiro cenário desta tabela.

| Total até a sincronização | Base c0e78335 | Anterior | Nova | Variação |
|---|---:|---:|---:|---:|
| 8.192 arquivos de 4 KiB | 8.270,18 | 8.302,00 | 8.195,31 | −1,3% |
| 64 arquivos de 2 MiB | 119,10 | 109,90 | 117,24 | +6,7% |
| 1 arquivo de 256 MiB | 78,87 | 76,50 | 76,45 | −0,1% |

A revisão terminou a cópia de arquivos pequenos antes da versão anterior em 11 das 12 rodadas. Com a sincronização individual, isso ocorreu em 6 das 12. Nos arquivos médios, o tempo total com sincronização aumentou em 8 das 12 rodadas. O arquivo grande ficou praticamente estável. As medições não sustentam um ganho uniforme de gravação em disco.

### Como medir

- Linux em Intel Core i9-14900HX, Rust 1.100.1. Binários compilados separadamente com `GT_NO_BUMP=1 cargo test --release --locked --no-default-features --test bench_release --no-run`. O teste executa diretamente o serviço de cópia. O último ajuste no controlador da interface foi medido na série gráfica.
- No [CSV do motor](copia-motor-2026-12-20.csv), `base` corresponde a `c0e78335`, `prev` à árvore local no início desta revisão e `final` ao motor com o registro de destinos e os ajustes de E/S. Todos usaram `--ignored --exact release_comparison --nocapture`, `GT_CASE=copy`, `GT_VERIFY=1`, oito leitores e até oito executores. Um arquivo isolado usa um executor. A gravação contínua opcional ficou desativada.
- A afinidade foi limitada às CPUs 0, 2, 4, 6, 8, 10, 12 e 14. Cada cenário teve um aquecimento por versão, descartado. As seis ordens possíveis das três versões alternaram-se por 18 rodadas em `tmpfs` e 12 por carga de SSD. São 162 amostras cronometradas do motor. O sistema permaneceu em uso. Outras validações e compilações ocorreram em parte da série, em geral com afinidade separada.
- Os dados de RAM foram recriados pelo gerador da revisão anterior. Nos SSDs, as origens estavam em Btrfs e o destino em ext4. Dados pseudoaleatórios com semente 12020, até 128 arquivos por subpasta, destino temporário novo por execução e `GT_BENCH_FLUSH=1`. O cache de leitura continuou aquecido. Cada execução conferiu os contadores e comparou os arquivos por SHA-256 fora do cronômetro.
- O Linux dispensa a dica de leitura sequencial abaixo de 64 KiB. Quando precisa recorrer à cópia por buffer, cada executor aloca conforme o trecho e reutiliza a memória até 1 MiB. O caminho de leitura antecipada continua usando seus três buffers.

## Propriedades e Desfazer

- Propriedades consulta metadados, links e espaço do volume em segundo plano. A janela recebe progresso e resultados pelo próprio canal. Fechar a janela ou mudar a seleção descarta resultados antigos. Uma chamada ao sistema já bloqueada pode terminar depois do cancelamento.
- Criar, renomear e desfazer uma edição usam caminhos capturados no pedido. A revisão protege arquivos com conteúdo e pastas não vazias. Cancelar a confirmação para remover cópias mantém a ação disponível.
- O motor informa apenas as raízes efetivamente criadas. Substituições, mesclas e pastas incompletas ficam fora da lista. Ao desfazer uma movimentação, o motor tenta restaurar o nome original. Se já estiver ocupado, escolhe outro livre. O histórico registra caminhos e não mantém uma cópia do conteúdo. As alterações de terceiros posteriores à conclusão continuam exigindo atenção na confirmação da exclusão.
- Quem constrói as estruturas Rust diretamente deve considerar o novo campo `OperationResult.created` e as alterações nos eventos de transferência. A versão 0.0.16 e a configuração existente do executável foram preservadas.

## Validação

Passaram 178 testes da suíte padrão e 11 executados separadamente, incluindo os de interface, medições e integrações locais. O Clippy passou com e sem GUI e avisos tratados como erros. A compilação de release foi feita com `GT_NO_BUMP=1 cargo build --locked --release`. Windows e macOS passaram nas verificações de compilação individuais. A execução foi testada apenas no Linux.

No Xvfb foram conferidas as janelas de propriedades de uma pasta, de um volume e a aba Compartilhar. Também foram testados criar, renomear, desfazer, recusar a remoção de uma pasta com conteúdo, tentar novamente, cancelar e confirmar a exclusão de uma cópia e devolver um arquivo movido com nome em conflito. A leitura e a gravação da área de transferência Wayland foram verificadas em KWin virtual. Os testes usaram arquivos temporários. Não houve alteração na configuração do Samba nem teste de latência com compartilhamento de rede real.
