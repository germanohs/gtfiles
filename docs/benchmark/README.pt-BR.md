# GT Files · Desempenho

[English](README.md) · **Português** · [GT Files](../../README.pt-BR.md) · [Relatório 0.0.13](../releases/v0.0.13.md)

## Uso e desempenho no Linux

[Testes da versão em desenvolvimento, 26 de dezembro de 2026](estudos/usabilidade-desempenho-2026-12-26.md) · Duplicação, perfil Maquina DEV, navegação, pesquisa, cópia e recuperação de falhas.

## Abertura no Wayland

Em 26 de dezembro de 2026, abrimos cada versão para Linux x64 cinco vezes em uma sessão virtual do KWin. As duas abriram a mesma pasta com 100 mil arquivos de texto vazios em tmpfs, com janela de 1200 × 800 e a busca por atualizações desligada. Invertemos a ordem das versões a cada rodada.

| Mediana por processo | 0.0.20 | 2.0.0 |
|---|---:|---:|
| Tempo de CPU nos três primeiros segundos | 350 ms | 600 ms |
| Memória residente após três segundos | 185,1 MiB | 253,4 MiB |

O tempo de CPU soma o tempo de usuário e de sistema em `/proc/PID/stat`. A memória vem de `VmRSS` em `/proc/PID/status`. Os valores descrevem o consumo de recursos em uma máquina. O teste não mede quanto tempo a janela leva para responder. [Medições por rodada](estudos/interface-wayland-2026-12-26.csv)

## Estudos no Linux

- [Limite de antecipação de gravação no Btrfs de 64 para 32 MiB](estudos/limite-32-mib-btrfs-2026-12-20.md) · [Medições por rodada](estudos/limite-32-mib-btrfs-2026-12-20.csv)
- [Limite de antecipação de gravação no Btrfs de 96 para 64 MiB](estudos/limite-64-mib-btrfs-2026-12-20.md) · [Medições por rodada](estudos/limite-64-mib-btrfs-2026-12-20.csv)
- [Novo teste dos 44,8% no Samsung com Btrfs](estudos/reteste-gravacao-btrfs-2026-12-20.md) · [Medições por rodada](estudos/reteste-gravacao-btrfs-2026-12-20.csv)
- [Cópia simultânea de arquivos grandes para o Samsung com Btrfs](estudos/lotes-grandes-btrfs-2026-12-20.md) · [Medições por rodada](estudos/lotes-grandes-btrfs-2026-12-20.csv)
- [Arquivos grandes do Kingston para o Samsung com Btrfs](estudos/arquivos-grandes-btrfs-2026-12-20.md) · [Medições por rodada](estudos/arquivos-grandes-btrfs-2026-12-20.csv)
- [Cópia do Kingston para o Samsung com Btrfs](estudos/copia-btrfs-2026-12-20.md) · [Medições por rodada](estudos/copia-btrfs-2026-12-20.csv)
- [Milhares de arquivos pequenos entre SSDs](estudos/arquivos-pequenos-ssd-2026-12-20.md) · [Medições por rodada](estudos/arquivos-pequenos-ssd-2026-12-20.csv)
- [Cópia entre SSDs NVMe nos dois sentidos](estudos/copia-ssd-2026-12-20.md) · [Medições por rodada](estudos/copia-ssd-2026-12-20.csv)
- [Cópia, Propriedades e Desfazer no Linux](estudos/copia-desfazer-2026-12-20.md) · [Medições da interface](estudos/copia-interface-2026-12-20.csv) · [Medições do motor](estudos/copia-motor-2026-12-20.csv)
- [Refatoração, busca e cópia em memória no Linux](estudos/refatoracao-2026-12-20.md) · [Medições por rodada](estudos/refatoracao-2026-12-20.csv)
- [Gravação contínua em dois SSDs no Linux](estudos/io-2026-12-19.md) · [Medições por rodada](estudos/io-2026-12-19.csv)
- [Distribuição da cópia por quantidade e tamanho dos arquivos](estudos/fila-copia-2026-12-19.md) · [Medições por rodada](estudos/fila-copia-2026-12-19.csv)
- [Melhorias no Linux incluídas na 0.0.15](../../README.pt-BR.md#desempenho) · [Dados por rodada](estudos/revisao-2026-12-18.csv) · [Método](estudos/revisao-2026-12-18.md)

## Linux · 0.0.13

Linux com Intel Core i9-14900HX e Samsung 9100 PRO. Oito rodadas por versão após aquecimento, em ordem alternada. A cópia no mesmo volume Btrfs pode usar reflink. A pesquisa usou 32 leitores, sem índice. As pequenas diferenças de busca variaram entre rodadas.

![Tempos de cópia e pesquisa no Linux](v0.0.13/tempos.png)

| Operação | 0.0.12 | 0.0.13 | Variação de tempo | Vitórias da 0.0.13 |
|---|---:|---:|---:|---:|
| Cópia de 123.966 arquivos | 1.401,61 ms | 1.185,77 ms | -15,4% | 7/8 |
| Busca por “no-undo” | 267,62 ms | 260,67 ms | -2,6% | 4/8 |
| “cod-estabel” · UTF-8 ou Latin-1 | 222,80 ms | 203,06 ms | -8,9% | 5/8 |
| “cod-estabel” · modo automático estrito | 73,93 ms | 72,89 ms | -1,4% | 5/8 |

Em projetos com codificações mistas, prefira **Auto (UTF-8 → ISO-8859-1)**. A busca por `cod-estabel` encontrou 176.824 linhas nesse modo e 9.902 no estrito. Compare os tempos dentro do mesmo modo.

[CSV](v0.0.13/medicoes.csv) · [Latin-1](v0.0.13/flex.csv)

## Linux · 0.0.14

![Tempos de cópia e exclusão da pasta Fontes no Linux](v0.0.14/linux-pt.svg)

| Pasta Fontes, 123.966 arquivos, 1.796 pastas, 3,61 GB | Cópia | Exclusão |
|---|---:|---:|
| **GT Files 0.0.14** | **1,20 s** (1,20 a 1,24) | **1,27 s** (1,17 a 1,34) |
| `cp -a --reflink=auto` / `rm -rf` | 1,54 s (1,51 a 2,04) | 1,37 s (0,90 a 1,38) |
| Nautilus | 3,53 s (3,51 a 3,82) | 6,22 s (6,16 a 6,39) |
| `rsync -a` | 8,77 s (7,90 a 8,94) | |
| Dolphin | 247,95 s (227,03 a 267,11) | 1,34 s (1,34 a 1,91) |

Mesmo Samsung 9100 PRO com Btrfs, então todos os programas, menos o `rsync`, clonaram os blocos: cerca de 165 MB de espaço novo por cópia, contra 1,5 GB do `rsync`. Cache de leitura quente, 3 rodadas com a ordem trocando a cada rodada, numa sessão D-Bus privada com tela virtual do KWin, então nenhuma janela apareceu na área de trabalho. Nautilus e Dolphin foram comandados por D-Bus, e o tempo deles termina quando a cópia está completa ou a pasta sumiu. Toda cópia foi conferida, byte a byte na primeira rodada e por contagem e tamanho nas outras, e a origem ficou intacta. Script: [`scripts/linux/benchmark-outros.sh`](../../scripts/linux/benchmark-outros.sh). [Cópia](v0.0.14/linux-copy.tsv) · [Exclusão](v0.0.14/linux-delete.tsv)

## Cópia no mesmo volume

![GT Files × GNU cp](v0.0.13/copia.png)

O teste de 3,61 GB inclui 123.966 arquivos. Conferimos as cópias de aquecimento com SHA-256. A taxa mede cópias lógicas e exclui gravações posteriores do sistema.

[GNU cp · ripgrep](v0.0.13/references.csv) · [CPU](v0.0.13/tune.csv) · [Threads](v0.0.13/sweep.csv)

## Busca de conteúdo

![Escalonamento da busca](v0.0.13/leitores.png)

Esta série independente usou o modo estrito para `cod-estabel` e o flexível para `no-undo`. A segunda busca retornou 1.997.187 linhas em 94.766 arquivos, com prévias. Ajuste o número de leitores em Datas e threads. [CSV](v0.0.13/readers.csv)

## Medições do SSD

![Samsung 9100 PRO · fio](v0.0.13/iops.png)

As leituras aleatórias sintéticas de 4 KiB medem o SSD separadamente do GT Files. Com fila de 16 por leitor, passar de 16 para 32 leitores elevou os IOPS em 1,2% e a média do p99 de 650 para 5.833 microssegundos. [CSV](v0.0.13/iops.csv)

## Testes históricos

[0.0.12 · Linux](../releases/v0.0.12.md) · [0.0.11 · Linux](../releases/v0.0.11.md) · [0.0.10](../releases/v0.0.10.md) · [0.0.9](../releases/v0.0.9.md) · [0.0.8](../releases/v0.0.8.md) · [0.0.7](../releases/v0.0.7.md) · [0.0.7 × 0.0.6](v0.0.7/README.pt-BR.md)

<details>
<summary>Gráficos anteriores do Linux, scripts e dados brutos</summary>

## Desempenho no Linux · 0.0.10 × 0.0.11

Seis rodadas por versão após aquecimento. O tempo de busca mudou pouco. A mediana da cópia e o tempo de CPU por quadro aumentaram. Os intervalos se sobrepõem nas três operações, por isso as medições não demonstram ganho consistente.

![Desempenho no Linux · 0.0.10 × 0.0.11](v0.0.11/tempos.png)

| Operação | 0.0.10 | 0.0.11 | Variação do tempo |
|---|---:|---:|---:|
| Busca literal | 70,54 ms | 70,85 ms | +0,4% |
| Resultados · CPU/quadro | 0,310 ms | 0,510 ms | +64,4% |
| Cópia · 3,61 GB | 1494,6 ms | 1752,1 ms | +17,2% |

[CSV](v0.0.11/medicoes.csv)

Em 13/12/2026 alternamos a ordem das compilações nativas em um Intel Core i9-14900HX com Btrfs. A rodada 0 aqueceu o cache e ficou fora das medianas. A variação percentual é a razão entre a mediana nova e a anterior menos um, multiplicada por 100.

- A busca literal por `cod-estabel` sem índice examinou 123.966 arquivos. As versões retornaram a mesma assinatura dos resultados e 9.902 linhas correspondentes.
- A pesquisa por `no-undo` retornou 94.766 arquivos e 1.997.187 linhas. Cada rodada usa a mediana de dez tempos de CPU do painel egui de 1500 × 480 em quatro posições de rolagem. A medição exclui a apresentação pela GPU e a latência de entrada.
- A cópia de 3.612.101.379 bytes no mesmo volume pode se beneficiar de reflinks do Btrfs. Verificamos os 123.966 arquivos das duas cópias de aquecimento com SHA-256. A lista de arquivos, os tamanhos, os modos e as datas de modificação da origem permaneceram iguais.

## Testes anteriores

> **Sobre o nome e a versão.** O teste foi feito em 07/12/2026 com a versão 4.0.42, quando o programa ainda se chamava GHS Explorer. O GT Files 0.0.1 é o mesmo código com o nome novo, e o teste não foi repetido depois da troca. As capturas da página Operações são do dia do teste.

## GT Files 0.0.4 no Linux (09/12/2026)

A pasta Fontes (122.996 arquivos, 1.742 pastas, 3,6 GB) copiada e depois excluída com o GT Files 0.0.4, os gerenciadores de arquivos do KDE e do GNOME e os comandos de terminal mais usados. Mesmo disco NVMe com Btrfs, clonagem de blocos ligada, cache de leitura quente, 3 rodadas com a ordem dos programas trocando a cada rodada, numa sessão privada com uma tela virtual do KWin. Dados brutos: [`dados/linux-0.0.4-copia.tsv`](dados/linux-0.0.4-copia.tsv) e [`dados/linux-0.0.4-exclusao.tsv`](dados/linux-0.0.4-exclusao.tsv).

### Cópia

![Tempo para copiar a pasta Fontes com cada programa](imagens/outros-programas-0.0.4.svg)

| Programa | Rodada 1 | Rodada 2 | Rodada 3 | **Mediana** |
|---|---:|---:|---:|---:|
| **GT Files 0.0.4** | 1,588 | 2,093 | 2,201 | **2,093 s** |
| `cp -a --reflink=auto` | 3,025 | 1,608 | 2,963 | **2,963 s** |
| Nautilus 51.2 | 6,817 | 6,649 | 4,636 | **6,649 s** |
| `rsync -a` | 13,584 | 15,304 | 13,641 | **13,641 s** |
| Dolphin 26.08.3 | 360,326 | 326,723 | 250,815 | **326,723 s** |

### Exclusão

![Tempo para excluir a pasta Fontes com cada programa](imagens/exclusao-0.0.4.svg)

| Programa | Rodada 1 | Rodada 2 | Rodada 3 | **Mediana** |
|---|---:|---:|---:|---:|
| `rm -rf` | 1,071 | 1,409 | 1,042 | **1,071 s** |
| **GT Files 0.0.4** | 1,524 | 0,966 | 1,477 | **1,477 s** |
| Dolphin 26.08.3 | 1,706 | 1,536 | 1,181 | **1,536 s** |
| Nautilus 51.2 | 6,235 | 6,152 | 6,134 | **6,152 s** |

### O que concluir

- **As rodadas foram ruidosas.** O `cp` levou de 1,6 a 3,0 s e o Dolphin de 251 a 360 s. O GT Files teve a melhor mediana na cópia, mas na melhor rodada dele (1,59 s) o `cp` levou 1,61 s: os dois não se distinguem nesta série. Na exclusão o `rm` ficou à frente na mediana, e a faixa do GT Files (0,97 a 1,52 s) se cruza com a do Dolphin.
- **A primeira série completa foi descartada.** Ela rodou com a máquina virtual aberta (8 GB de memória, com o PC usando swap) e todos os programas ficaram cerca de duas vezes mais lentos, então foi refeita com a máquina fechada. A série acima é a segunda.
- **Conferência do motor.** Para ver se a versão 0.0.4 perdeu velocidade em relação à 0.0.3, o teste do motor (`tests/bench_engine.rs`, o mesmo motor sem a janela) foi rodado 3 vezes ao lado do `cp` e do `rm`: o GT Files copiou em 2,38, 2,23 e 2,24 s (`cp`: 3,13, 3,11 e 3,10 s) e excluiu em 1,74, 1,58 e 1,76 s (`rm`: 1,44, 1,77 e 1,57 s). Então o motor é mais rápido que o `cp` e igual ao `rm`. A versão 0.0.3 não foi medida de novo, então não se sabe se a 0.0.4 perdeu algo na exclusão: a exclusão de 0,87 s de 08/12 estava à frente do `rm`, e hoje não está.
- **Sem Nautilus na primeira tentativa.** Ele não estava instalado nesse dia e foi instalado para a segunda série.

A página Operações no fim da última rodada de cada um (o programa estava em português; o relógio é o do motor):

![GT Files 0.0.4, cópia](imagens/gt-operacoes-copia-0.0.4.png)

![GT Files 0.0.4, exclusão](imagens/gt-operacoes-exclusao-0.0.4.png)

## GT Files 0.0.3 contra outros programas (08/12/2026)

A pasta Fontes (122.996 arquivos, 1.742 pastas, 3,6 GB) copiada e depois excluída com o GT Files 0.0.3, os gerenciadores de arquivos do KDE e do GNOME e os comandos de terminal mais usados. Mesmo disco NVMe com Btrfs, clonagem de blocos ligada, cache de leitura quente, mediana de 3 rodadas com a ordem dos programas trocando a cada rodada. Tudo rodou numa sessão privada com uma tela virtual do KWin, então nenhuma janela apareceu na área de trabalho.

### Cópia

![Tempo para copiar a pasta Fontes com todos os programas](imagens/outros-programas.svg)

| Programa | Rodada 1 | Rodada 2 | Rodada 3 | **Mediana** | O GT Files é |
|---|---:|---:|---:|---:|---:|
| **GT Files 0.0.3** | 1,134 | 1,134 | 1,184 | **1,134 s** | |
| `cp -a --reflink=auto` (GNU coreutils 9.12) | 1,415 | 1,363 | 1,496 | **1,415 s** | 1,2x mais rápido |
| Nautilus 51.2 (Arquivos do GNOME) | 3,629 | 3,562 | 3,329 | **3,562 s** | 3,1x mais rápido |
| `rsync -a` 3.5.2 | 10,485 | 11,376 | 11,623 | **11,376 s** | 10x mais rápido |
| Dolphin 26.08.3 | 205,860 | 214,491 | 198,465 | **205,860 s** | 182x mais rápido |

Toda cópia foi conferida: byte a byte na rodada 1 e pela contagem de arquivos, pastas e bytes nas outras. A origem só foi lida e a impressão digital dela não mudou. O `rsync` não clona blocos, então gravou cerca de 1,5 GB de dados; os outros ocuparam cerca de 160 MB de espaço novo.

### Exclusão

Cada rodada exclui uma cópia nova da pasta (exclusão definitiva, sem lixeira).

![Tempo para excluir a pasta Fontes com todos os programas](imagens/exclusao.svg)

| Programa | Rodada 1 | Rodada 2 | Rodada 3 | **Mediana** | O GT Files é |
|---|---:|---:|---:|---:|---:|
| **GT Files 0.0.3** | 0,904 | 0,820 | 0,870 | **0,870 s** | |
| `rm -rf` (GNU coreutils 9.12) | 0,948 | 0,967 | 1,003 | **0,967 s** | 1,1x mais rápido |
| Dolphin 26.08.3 | 1,343 | 1,092 | 1,147 | **1,147 s** | 1,3x mais rápido |
| Nautilus 51.2 | 3,438 | 3,808 | 3,438 | **3,438 s** | 4,0x mais rápido |

### Como cada um foi cronometrado

- **`cp`, `rsync`, `rm`:** do início ao fim do comando.
- **GT Files:** o relógio do próprio programa, do pedido (o mesmo caminho do Colar e do Excluir confirmado) até o fim da operação.
- **Nautilus:** a cópia e a exclusão são pedidas pela interface D-Bus dele (`FileOperations2.CopyURIs` e `DeleteURIs`). O Nautilus sempre pergunta antes de excluir de vez; o script aperta Excluir pela acessibilidade, e o relógio começa nesse clique.
- **Dolphin:** as ações "Copiar para outra exibição" e "Excluir", disparadas por D-Bus num Dolphin com perfil padrão separado, com a confirmação de exclusão desligada.
- **Fim do Nautilus e do Dolphin:** o script vê de fora: a cópia termina quando o destino tem os 122.996 arquivos (conferido a cada 0,25 s, então esses tempos podem estar alguns décimos de segundo acima) e a exclusão termina quando a pasta some (conferido a cada 0,05 s).

### O que mudou na 0.0.3

Em 08/12 o GT Files 0.0.2 levou 2,8 s na mesma cópia, contra 1,6 s do `cp`. A versão 0.0.3 grava cada arquivo novo sem nome e só dá o nome quando ele está completo, abre cada pasta de destino uma vez por thread, não confere de novo as pastas que a varredura já conhece e usa 4 threads de cópia no Btrfs, onde mais threads só disputam as mesmas travas. A exclusão agora trabalha pasta por pasta: cada pasta é aberta uma vez, sem seguir links, e cada arquivo é conferido (mesmo inode, tamanho e data da varredura) e apagado pelo nome dentro dela, com 2 threads no Btrfs.

A página Operações ao fim de uma cópia e de uma exclusão (o relógio é o do motor):

![GT Files 0.0.3, cópia](imagens/gt-operacoes-copia-0.0.3.png)

![GT Files 0.0.3, exclusão](imagens/gt-operacoes-exclusao-0.0.3.png)

## O teste de 07/12 com o Dolphin (versão 4.0.42)

![Tempo para copiar a pasta Fontes](imagens/copia-fontes.svg)

### Resultado

Pasta **Fontes**: 122.996 arquivos, 1.742 pastas, 3.597.262.319 bytes (3,35 GiB), tamanho médio de 29 KB por arquivo. Mediana de 3 rodadas de cada programa.

| Cenário | Dolphin 26.08.3 | GT Files | Diferença |
|---|---:|---:|---:|
| Com clonagem de blocos (o padrão em Btrfs) | 217,1 s | 2,5 s | 87,7 vezes |
| A mesma coisa, somando o `sync` depois da cópia | 217,2 s | 2,6 s | 83,5 vezes |
| Sem clonagem: os 3,6 GB são gravados de verdade | 216,3 s | 3,4 s | 64,1 vezes |
| A mesma coisa, somando o `sync` depois da cópia | 216,5 s | 3,6 s | 60,4 vezes |

Em arquivos por segundo: o GT Files copiou cerca de 49.700 arquivos por segundo com clonagem e 36.400 por segundo gravando os dados (1,07 GB/s). O Dolphin ficou em cerca de 570 arquivos por segundo nos dois cenários.

Uma primeira série do cenário com clonagem, feita uma hora antes e sem medir o `sync`, deu 211,1 s para o Dolphin e 2,4 s para o GT Files (88,4 vezes).

## Ambiente

| Item | Valor |
|---|---|
| Processador | Intel Core i9-14900HX, 32 threads |
| Memória | 31 GiB |
| Disco | Samsung SSD 9100 PRO 1 TB (NVMe), origem e destino no mesmo disco |
| Sistema de arquivos | Btrfs (`noatime`, `compress=zstd:1`, `ssd`, `discard=async`) |
| Sistema | CachyOS, kernel 7.3.8-1-cachyos, KDE Plasma 6.8.4 em Wayland |
| Dolphin | 26.08.3, com KIO 6.32.0 |
| GT Files | build 4.0.42 de 07/12/2026 (ainda com o nome GHS Explorer), compilado em modo release com rustc 1.100.1 e `target-cpu=native` |
| Threads do GT Files | o padrão do programa: 32 de varredura e 8 de cópia |

## Como foi medido

O teste é o script [`scripts/linux/benchmark-copia.sh`](../../scripts/linux/benchmark-copia.sh). Ele garante as mesmas condições para os dois programas:

- **Mesma origem e mesmo disco de destino.** O destino começa vazio em toda rodada.
- **Cache de leitura quente para os dois.** Antes de começar, o script lê todos os arquivos da origem uma vez. O teste não mede leitura fria do disco.
- **Ordem alternada.** Rodada 1: Dolphin e depois GT Files. Rodada 2: o contrário. Rodada 3: como a primeira.
- **Só o tempo da operação.** O tempo de abrir a janela de cada programa não entra na conta.
- **Dolphin:** a cópia é a ação "Copiar para outra exibição" (o mesmo motor do Colar, `KIO::copy`), disparada por D-Bus em um Dolphin aberto com perfil padrão separado. O início é a chamada da ação e o fim é o encerramento da notificação de progresso, os dois lidos no barramento D-Bus.
- **GT Files:** a cópia segue o mesmo caminho do Colar. O próprio programa informa o tempo entre o pedido da cópia e o fim da operação.
- **`sync` medido à parte.** Logo depois de cada cópia o script roda `sync -f` no destino e anota quanto tempo levou. O GT Files não faz `fsync` por conta própria.
- **Conferência.** Em toda rodada o script conta arquivos, pastas e bytes da cópia e compara com a origem. Na rodada 1 de cada programa ele também compara o conteúdo, byte a byte (`diff -rq`). Todas as cópias conferiram.
- **Origem intocada.** A origem só é lida. O script calcula uma impressão digital dela (nomes, tamanhos e datas) antes e depois de cada série, e ela não mudou em nenhuma.

### Os dois cenários

Em Btrfs, quando origem e destino estão no mesmo disco, os dois programas **clonam os blocos** em vez de regravar os dados. A cópia de 3,6 GB ocupou só cerca de 160 MB novos no disco, tanto no Dolphin quanto no GT Files. Nesse cenário o disco quase não trabalha e o teste mede o custo que cada programa tem por arquivo.

Para medir também a gravação de verdade, o segundo cenário cria a pasta de destino com `chattr +C` (sem cópia-na-escrita), o que impede a clonagem. Aí os dois programas gravaram os dados: cada cópia ocupou cerca de 3,95 GB novos no disco.

## Tempos de cada rodada

Tempo da cópia e, entre parênteses, o tempo do `sync` em seguida. Em segundos.

**Com clonagem de blocos**

| Rodada | Dolphin | GT Files |
|---|---:|---:|
| 1 | 217,104 (0,080) | 2,447 (0,154) |
| 2 | 217,367 (0,082) | 2,504 (0,136) |
| 3 | 215,402 (0,065) | 2,476 (0,118) |
| **Mediana** | **217,104** | **2,476** |

**Sem clonagem, gravando os dados**

| Rodada | Dolphin | GT Files |
|---|---:|---:|
| 1 | 216,321 (0,172) | 3,375 (0,210) |
| 2 | 219,168 (0,251) | 3,428 (0,338) |
| 3 | 212,677 (0,331) | 3,048 (0,084) |
| **Mediana** | **216,321** | **3,375** |

## Primeira série com outros programas (GT Files 0.0.2, 08/12/2026)

Antes das mudanças da 0.0.3, a mesma pasta Fontes, no mesmo disco e com clonagem de blocos, também foi copiada com o gerenciador de arquivos do GNOME e com os dois comandos de terminal mais usados. O GT Files é a versão 0.0.2. Mediana de 3 rodadas, com a ordem dos programas trocando a cada rodada; todas as cópias foram conferidas (byte a byte na rodada 1, por contagem e tamanho nas outras), e a origem ficou intacta.

| Programa | Rodada 1 | Rodada 2 | Rodada 3 | **Mediana** | Espaço novo no disco |
|---|---:|---:|---:|---:|---:|
| `cp -a --reflink=auto` (GNU coreutils 9.12) | 1,665 | 1,610 | 1,586 | **1,610 s** | cerca de 170 MB |
| GT Files 0.0.2 | 2,889 | 2,803 | 2,799 | **2,803 s** | cerca de 170 MB |
| Nautilus 51.2 (Arquivos do GNOME) | 3,861 | 3,825 | 3,783 | **3,825 s** | cerca de 175 MB |
| `rsync -a` 3.5.2 | 10,837 | 9,134 | 8,602 | **9,134 s** | cerca de 1,5 GB |

O que estes números dizem:

- **O `cp` foi mais rápido que o GT Files**: 1,6 s contra 2,8 s. O `cp` é um comando de terminal, sem janela, sem inventário antes de começar e sem relatório de progresso. O GT Files primeiro lista a árvore inteira e depois copia em paralelo, por isso consegue mostrar a porcentagem, a velocidade e o tempo restante.
- **Entre os gerenciadores de arquivos com janela, o GT Files foi o mais rápido medido**: 1,4 vez mais rápido que o Nautilus (2,8 s contra 3,8 s) e cerca de 78 vezes mais rápido que o Dolphin (217,1 s na série de 07/12, não repetida em 08/12).
- **O `rsync` não clona blocos**, então gravou cerca de 1,5 GB de dados e não é diretamente comparável com os outros.
- **O GT Files levou 2,8 s aqui e 2,5 s em 07/12.** Esta série rodou dentro de uma sessão virtual do KWin, para não abrir janelas na tela, o que pode custar um pouco. Os outros programas rodaram na mesma sessão.
- **Como cada um foi cronometrado.** `cp` e `rsync`: do início ao fim do comando. Nautilus: a cópia é pedida pela interface D-Bus dele (`FileOperations2.CopyURIs`, o mesmo motor do Colar), e o fim é quando o destino tem os 122.996 arquivos; o script confere isso a cada 0,25 s e cada conferência percorre a árvore, então o tempo do Nautilus pode estar alguns décimos de segundo acima do real. GT Files: o relógio do próprio programa, como no teste principal.

A página Operações do GT Files ao fim da rodada 3 (2,790 s no relógio do motor):

![GT Files, cópia na série com outros programas](imagens/gt-operacoes-outros-programas.png)

## Pasta pequena

Para ter um caso que qualquer pessoa consegue repetir com os mesmos arquivos, o teste também foi feito com o código-fonte público do crate `aws-lc-sys-0.47.0`: 2.091 arquivos, 265 pastas, 66,4 MB. Mediana de 3 rodadas.

| Cenário | Dolphin | GT Files | Diferença |
|---|---:|---:|---:|
| Com clonagem de blocos | 0,205 s | 0,076 s | 2,7 vezes |
| Sem clonagem, gravando os dados | 0,212 s | 0,084 s | 2,5 vezes |
| Sem clonagem, somando o `sync` | 0,392 s | 0,180 s | 2,2 vezes |

## O efeito das threads

A mesma cópia da pasta Fontes (com clonagem), só no GT Files, mudando o número de threads em **Configurações → Desempenho**. Mediana de 3 rodadas.

![Tempo do GT Files por número de threads](imagens/threads.svg)

| Threads de varredura / de cópia | Tempo | Ganho sobre 1 thread |
|---|---:|---:|
| 1 / 1 | 5,632 s | |
| 2 / 2 | 3,861 s | 1,5 vez |
| 4 / 4 | 2,679 s | 2,1 vezes |
| 8 / 8 | 2,489 s | 2,3 vezes |
| 32 / 8 (padrão) | 2,387 s | 2,4 vezes |
| 64 / 32 configurado, 64 / 8 efetivo | 2,422 s | 2,3 vezes |

Em Btrfs o programa limita sozinho as threads de cópia a 8. Por isso a última linha não melhora.

## Como ler estes números

- **A maior parte da diferença não vem das threads.** Com uma única thread o GT Files levou 5,6 s, contra 211 a 217 s do Dolphin. O multithread acrescenta cerca de 2,4 vezes em cima disso neste disco e nesta pasta.
- **A diferença cresce com o tamanho da árvore.** Na pasta de 2 mil arquivos ela é de 2 a 3 vezes. Na de 123 mil arquivos passa de 60 vezes. O custo do Dolphin por arquivo foi de cerca de 0,1 ms na pasta pequena e de 1,8 ms na grande. Isto é o que foi observado. A causa dentro do Dolphin e do KIO não foi investigada.
- **O resultado se mantém gravando os dados.** Sem clonagem, com os 3,6 GB escritos de verdade, o GT Files levou 3,4 s e o Dolphin 216,3 s.
- **É uma máquina, um disco e um sistema de arquivos.** Não foram medidos HD mecânico, pendrive, ext4, XFS, rede nem leitura com cache frio. Em disco lento a gravação domina o tempo e a diferença tende a ser menor.
- **O Dolphin foi medido com um monitor de D-Bus ligado**, que é como o script enxerga o início e o fim. O custo desse monitor não foi medido separadamente.
- **Entre o fim da cópia do Dolphin e o `sync` dele há um intervalo de até 0,5 s**, porque o script consulta o fim da operação duas vezes por segundo. Isso pode deixar o `sync` do Dolphin um pouco menor do que seria.
- **Os nomes dos arquivos da pasta Fontes não são publicados.** É uma pasta de trabalho real. Aqui aparecem só a quantidade e os tamanhos.

## Capturas de tela

A página Operações do GT Files ao fim da cópia, com clonagem (rodada 2, 2,494 s no relógio do programa):

![GT Files, cópia com clonagem](imagens/gt-operacoes-clonagem.png)

Sem clonagem, gravando os dados (rodada 2, 3,421 s):

![GT Files, cópia sem clonagem](imagens/gt-operacoes-gravacao.png)

Com uma única thread (5,626 s):

![GT Files, cópia com 1 thread](imagens/gt-operacoes-1-thread.png)

O destino da cópia feita pelo Dolphin, aberto em uma janela nova do Dolphin depois da rodada 3:

![Dolphin, destino da cópia](imagens/dolphin-destino.png)

O relógio que aparece na página Operações é o do motor de cópia. Os tempos das tabelas são um pouco maiores (de 3 a 11 ms) porque contam desde o pedido da cópia.

## Dados brutos

As tabelas geradas pelo script estão em [`dados/`](dados/), uma linha por cópia. Colunas: rodada, programa (`dolphin` ou `gt`, que é o GT Files), tempo da cópia em milissegundos, tempo do `sync` em milissegundos, arquivos, pastas e bytes encontrados na cópia, tipo de conferência (`conteudo` quando houve comparação byte a byte, `contagem` quando foram comparados só os totais) e espaço novo ocupado no disco, em bytes.

| Arquivo | Teste |
|---|---|
| [`fontes-clonagem.tsv`](dados/fontes-clonagem.tsv) | pasta Fontes, com clonagem |
| [`fontes-gravacao.tsv`](dados/fontes-gravacao.tsv) | pasta Fontes, sem clonagem |
| [`fontes-clonagem-primeira-serie.tsv`](dados/fontes-clonagem-primeira-serie.tsv) | primeira série com clonagem, sem a coluna do `sync` |
| [`pequena-clonagem.tsv`](dados/pequena-clonagem.tsv) e [`pequena-gravacao.tsv`](dados/pequena-gravacao.tsv) | pasta pequena, nos dois cenários |
| `threads-1x1.tsv` a `threads-64x32.tsv` | só o GT Files, por número de threads, sem a coluna do `sync` |
| [`fontes-outros-programas.tsv`](dados/fontes-outros-programas.tsv) | outros programas com o GT Files 0.0.2 (`cp`, `rsync`, `nautilus`, `gt`), sem a coluna do `sync` |
| [`fontes-todos-copia.tsv`](dados/fontes-todos-copia.tsv) | série do GT Files 0.0.3, cópia (`cp`, `rsync`, `nautilus`, `dolphin`, `gt`), sem a coluna do `sync` |
| [`fontes-todos-exclusao.tsv`](dados/fontes-todos-exclusao.tsv) | série do GT Files 0.0.3, exclusão (`rm`, `nautilus`, `dolphin`, `gt`); `conferido` vale `apagado` quando a pasta sumiu |

## Como reproduzir

Requisitos: KDE Plasma (com `dolphin`, `qdbus6`, `dbus-monitor` e `spectacle`), Python 3 e o GT Files compilado. A tela precisa ficar desbloqueada durante o teste.

```bash
cargo build --release
```

Cenário com clonagem, 3 rodadas:

```bash
scripts/linux/benchmark-copia.sh /caminho/da/pasta 3
```

Cenário sem clonagem (só faz diferença em Btrfs):

```bash
SEM_REFLINK=1 scripts/linux/benchmark-copia.sh /caminho/da/pasta 3
```

Só o GT Files, com 1 thread de varredura e 1 de cópia:

```bash
SO_GT=1 GT_THREADS=1/1 scripts/linux/benchmark-copia.sh /caminho/da/pasta 3
```

O script só lê a pasta de origem. As cópias vão para `target/bench/copia/` e são apagadas depois de conferidas. O resultado fica em `target/bench/resultado.tsv` e as capturas em `target/bench/shots/`. O Dolphin do teste roda com um perfil separado e não mexe nas suas configurações.

A série com outros programas usa o [`scripts/linux/benchmark-outros.sh`](../../scripts/linux/benchmark-outros.sh). Ele precisa de `kwin_wayland`, `nautilus`, `dolphin`, `qdbus6`, `rsync` e Python com AT-SPI (`at-spi2-core`), e roda tudo numa sessão D-Bus privada com uma tela virtual do KWin, então nenhuma janela aparece:

```bash
dbus-run-session -- scripts/linux/benchmark-outros.sh /caminho/da/pasta . 3
```

Série de exclusão (cada rodada exclui uma cópia nova feita em `target/bench/copia/`):

```bash
MODO=exclusao dbus-run-session -- scripts/linux/benchmark-outros.sh /caminho/da/pasta . 3
```

</details>
