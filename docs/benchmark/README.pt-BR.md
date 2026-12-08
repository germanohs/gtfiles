# Teste de cópia: GT Files × Dolphin

[English](README.md) | **Português**

Registro de um teste medido em 07/12/2026: copiar a mesma pasta, no mesmo disco, com o Dolphin (o gerenciador de arquivos do KDE) e com o GT Files. Os números abaixo são os medidos, sem arredondar a favor de ninguém, e o script que fez o teste está no repositório para qualquer pessoa repetir.

> **Sobre o nome e a versão.** O teste foi feito em 07/12/2026 com a versão 4.0.42, quando o programa ainda se chamava GHS Explorer. O GT Files 0.0.1 é o mesmo código com o nome novo, e o teste não foi repetido depois da troca. As capturas da página Operações são do dia do teste.

![Tempo para copiar a pasta Fontes](copia-fontes.svg)

## Resultado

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

O teste é o script [`scripts/benchmark-copia.sh`](../../scripts/benchmark-copia.sh). Ele garante as mesmas condições para os dois programas:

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

## Outros programas (08/12/2026)

A mesma pasta Fontes, no mesmo disco e com clonagem de blocos, também foi copiada com o gerenciador de arquivos do GNOME e com os dois comandos de terminal mais usados. O GT Files é a versão 0.0.2. Mediana de 3 rodadas, com a ordem dos programas trocando a cada rodada; todas as cópias foram conferidas (byte a byte na rodada 1, por contagem e tamanho nas outras), e a origem ficou intacta.

![Tempo para copiar a pasta Fontes com outros programas](outros-programas.svg)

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

![GT Files, cópia na série com outros programas](gt-operacoes-outros-programas.png)

## Pasta pequena

Para ter um caso que qualquer pessoa consegue repetir com os mesmos arquivos, o teste também foi feito com o código-fonte público do crate `aws-lc-sys-0.47.0`: 2.091 arquivos, 265 pastas, 66,4 MB. Mediana de 3 rodadas.

| Cenário | Dolphin | GT Files | Diferença |
|---|---:|---:|---:|
| Com clonagem de blocos | 0,205 s | 0,076 s | 2,7 vezes |
| Sem clonagem, gravando os dados | 0,212 s | 0,084 s | 2,5 vezes |
| Sem clonagem, somando o `sync` | 0,392 s | 0,180 s | 2,2 vezes |

## O efeito das threads

A mesma cópia da pasta Fontes (com clonagem), só no GT Files, mudando o número de threads em **Configurações → Desempenho**. Mediana de 3 rodadas.

![Tempo do GT Files por número de threads](threads.svg)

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

![GT Files, cópia com clonagem](gt-operacoes-clonagem.png)

Sem clonagem, gravando os dados (rodada 2, 3,421 s):

![GT Files, cópia sem clonagem](gt-operacoes-gravacao.png)

Com uma única thread (5,626 s):

![GT Files, cópia com 1 thread](gt-operacoes-1-thread.png)

O destino da cópia feita pelo Dolphin, aberto em uma janela nova do Dolphin depois da rodada 3:

![Dolphin, destino da cópia](dolphin-destino.png)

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
| [`fontes-outros-programas.tsv`](dados/fontes-outros-programas.tsv) | outros programas (`cp`, `rsync`, `nautilus`, `gt`), sem a coluna do `sync` |

## Como reproduzir

Requisitos: KDE Plasma (com `dolphin`, `qdbus6`, `dbus-monitor` e `spectacle`), Python 3 e o GT Files compilado. A tela precisa ficar desbloqueada durante o teste.

```bash
cargo build --release
```

Cenário com clonagem, 3 rodadas:

```bash
scripts/benchmark-copia.sh /caminho/da/pasta 3
```

Cenário sem clonagem (só faz diferença em Btrfs):

```bash
SEM_REFLINK=1 scripts/benchmark-copia.sh /caminho/da/pasta 3
```

Só o GT Files, com 1 thread de varredura e 1 de cópia:

```bash
SO_GT=1 GT_THREADS=1/1 scripts/benchmark-copia.sh /caminho/da/pasta 3
```

O script só lê a pasta de origem. As cópias vão para `target/bench/copia/` e são apagadas depois de conferidas. O resultado fica em `target/bench/resultado.tsv` e as capturas em `target/bench/shots/`. O Dolphin do teste roda com um perfil separado e não mexe nas suas configurações.

A série com outros programas usa o [`scripts/benchmark-outros.sh`](../../scripts/benchmark-outros.sh). Ele precisa de `kwin_wayland`, `nautilus` e `rsync`, e roda tudo numa sessão D-Bus privada com uma tela virtual do KWin, então nenhuma janela aparece:

```bash
dbus-run-session -- scripts/benchmark-outros.sh /caminho/da/pasta . 3
```
