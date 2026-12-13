# GT Files

[English](README.md) | **Português**

**Gerenciador de arquivos multithread para Windows e Linux, escrito em Rust.**

Navegue em abas, copie arquivos em paralelo e pesquise dentro dos arquivos com destaque das ocorrências. A interface usa egui com DirectX 12 no Windows e OpenGL no Linux (Wayland ou X11).

## GT Files 0.0.11

[Windows x64](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/GTFiles-0.0.11-windows-x86_64.zip) · [Linux x64](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/GTFiles-0.0.11-linux-x86_64.tar.gz) · [Fontes](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/GTFiles-0.0.11-source.zip) · [SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.11/SHA256SUMS) · [Manual](docs/MANUAL.pt-BR.md)

- Clique no nome da pasta atual ou no espaço livre da barra de endereços, ou pressione `Ctrl+L`, para selecionar o caminho completo.
- Pressione Enter em qualquer campo da pesquisa avançada para iniciar a busca com a mesma validação do botão Pesquisar.
- Arraste arquivos da lista ou do cabeçalho de um resultado para outro aplicativo. Ao cruzar a borda da janela, o GT Files inicia a transferência nativa no Windows, Wayland ou X11, sem tecla extra ou programa auxiliar.

## Desempenho no Linux · 0.0.10 × 0.0.11

Seis rodadas por versão após aquecimento. O tempo de busca mudou pouco. A mediana da cópia e o tempo de CPU por quadro aumentaram. Os intervalos se sobrepõem nas três operações, por isso as medições não demonstram ganho consistente.

![Desempenho no Linux · 0.0.10 × 0.0.11](docs/benchmark/v0.0.11/tempos.png)

| Operação | 0.0.10 | 0.0.11 | Variação do tempo |
|---|---:|---:|---:|
| Busca literal | 70,54 ms | 70,85 ms | +0,4% |
| Resultados · CPU/quadro | 0,310 ms | 0,510 ms | +64,4% |
| Cópia · 3,61 GB | 1494,6 ms | 1752,1 ms | +17,2% |

[CSV](docs/benchmark/v0.0.11/medicoes.csv) · [Método](docs/benchmark/README.pt-BR.md)

![Explorador no tema escuro](docs/images/01_explorador_escuro.png)

> A interface existe em português e inglês: segue o idioma do sistema e pode ser trocada em Configurações → Aparência → Idioma. As capturas de tela mostram a interface em inglês.

## O que roda em paralelo

| Tarefa | Como o GT Files faz |
|---|---|
| **Copiar** | Inventário completo da origem com várias threads e, em seguida, vários arquivos copiados ao mesmo tempo. As pastas do destino são criadas em paralelo, nível por nível. Os arquivos maiores entram primeiro na fila. Cada thread mantém a pasta de destino aberta, e um arquivo novo só ganha o nome quando está completo. Os contadores de progresso não usam travas. |
| **Excluir** | Inventário em paralelo e depois exclusão pasta por pasta: cada pasta é aberta uma vez, sem seguir links, e cada arquivo é conferido e apagado pelo nome dentro dela. As pastas vazias saem por último, das mais fundas para as mais rasas. |
| **Listar uma pasta** | Acima de 2.048 itens, os metadados são lidos com todos os núcleos. Acima de 20 mil itens, a ordenação também é paralela. |
| **Buscar nas subpastas** | Varredura paralela: várias threads disputam uma pilha compartilhada de pastas. |
| **Pesquisar dentro dos arquivos** | Leitura em paralelo com busca SIMD e descarte antecipado de arquivos binários. |
| **Calcular o tamanho de uma pasta** | Até 32 threads, na janela Propriedades. |
| **Várias operações ao mesmo tempo** | Cópias, exclusões e compactações rodam juntas, cada uma com velocidade, tempo restante e threads na página Operações. |

O número de threads de cópia e de exclusão é ajustável de 1 a 64 em **Configurações → Desempenho**, com perfis prontos para NVMe e para HD/USB. Em Btrfs o programa limita sozinho os workers (4 na cópia, 2 na exclusão), porque ali mais threads deixam a operação mais lenta.

![Seção Desempenho das Configurações: threads de cópia e de exclusão e perfis prontos](docs/images/08_desempenho_threads.png)

## Comparativo com o Dolphin

O teste copia uma pasta de trabalho real, com 122.996 arquivos e 3,6 GB, dentro do mesmo disco NVMe com Btrfs, com o Dolphin (o gerenciador de arquivos do KDE) e com o GT Files. Os valores são a mediana de 3 rodadas de cada programa, com todas as cópias conferidas.

![Tempo para copiar a pasta Fontes: GT Files 2,5 s, Dolphin 217,1 s](docs/benchmark/copia-fontes.svg)

| Cenário | Dolphin 26.08.3 | GT Files | Ganho |
|---|---:|---:|---:|
| 123 mil arquivos, com clonagem de blocos (o padrão em Btrfs) | 217,1 s | **2,5 s** | **87,7 vezes** |
| 123 mil arquivos, sem clonagem, gravando os 3,6 GB de verdade | 216,3 s | **3,4 s** | **64,1 vezes** |
| Pasta pequena, com 2.091 arquivos | 0,205 s | **0,076 s** | **2,7 vezes** |

Em arquivos por segundo, o GT Files copiou cerca de 49.700 arquivos por segundo com clonagem e 36.400 por segundo gravando os dados (1,07 GB/s). O Dolphin ficou em cerca de 570 arquivos por segundo nos dois cenários.

A página Operações do GT Files ao fim de uma das cópias com clonagem, com o tempo e as threads usadas:

![Página Operações ao fim da cópia: 122.996 arquivos em 2,494 s com 32/8 threads](docs/benchmark/gt-operacoes-clonagem.png)

### O ganho das threads

A mesma cópia, só no GT Files, mudando o número de threads nas configurações:

![Tempo do GT Files por número de threads: de 5,63 s com 1 thread a 2,39 s no padrão](docs/benchmark/threads.svg)

| Threads de varredura / de cópia | Tempo | Ganho sobre 1 thread |
|---|---:|---:|
| 1 / 1 | 5,6 s | |
| 2 / 2 | 3,9 s | 1,5 vez |
| 4 / 4 | 2,7 s | 2,1 vezes |
| 8 / 8 | 2,5 s | 2,3 vezes |
| 32 / 8 (padrão) | **2,4 s** | **2,4 vezes** |

### Para ler estes números do jeito certo

- **As threads respondem por um ganho de 2,4 vezes** nesta pasta e neste disco: de 5,6 s com uma thread para 2,4 s no padrão. O restante da diferença para o Dolphin vem do custo menor por arquivo, que aparece mesmo com uma única thread.
- **A diferença cresce com o tamanho da árvore.** Com 2 mil arquivos o GT Files é de 2 a 3 vezes mais rápido. Com 123 mil, mais de 60 vezes.
- **Clonagem de blocos.** Em Btrfs, quando origem e destino estão no mesmo disco, os dois programas clonam os blocos em vez de regravar os dados. Por isso o teste foi repetido com a clonagem desligada, e o resultado se manteve: 3,4 s contra 216,3 s.
- **O teste foi feito em 07/12/2026 com a versão 4.0.42**, quando o programa ainda se chamava GHS Explorer. O GT Files 0.0.1 é o mesmo código com o nome novo, e o teste não foi repetido depois da troca.
- **É uma máquina, um disco e um sistema de arquivos**: SSD NVMe com Btrfs e cache de leitura quente. Em disco lento a gravação domina o tempo e a diferença tende a ser menor.

O [registro completo do teste](docs/benchmark/README.pt-BR.md) traz o método, o tempo de cada rodada, as capturas de tela, os dados brutos e o script para repetir.

### Outros programas

A mesma pasta, copiada e depois excluída em 09/12/2026 com o GT Files 0.0.4 e outros programas (mesmo disco, com clonagem, mediana de 3 rodadas, toda cópia conferida). As rodadas variaram muito nesse dia (o `cp` levou de 1,6 a 3,0 s), então as faixas importam tanto quanto as medianas:

![Tempo para copiar a pasta: GT Files 2,09 s, cp 2,96 s, Nautilus 6,65 s, rsync 13,64 s, Dolphin 326,72 s](docs/benchmark/outros-programas-0.0.4.svg)

![Tempo para excluir a pasta: rm 1,07 s, GT Files 1,48 s, Dolphin 1,54 s, Nautilus 6,15 s](docs/benchmark/exclusao-0.0.4.svg)

| Programa | Cópia (mediana, faixa) | Exclusão (mediana, faixa) |
|---|---:|---:|
| **GT Files 0.0.4** | **2,09 s** (1,59 a 2,20) | 1,48 s (0,97 a 1,52) |
| `cp -a` / `rm -rf` (comandos de terminal) | 2,96 s (1,61 a 3,03) | **1,07 s** (1,04 a 1,41) |
| Nautilus 51.2 (Arquivos do GNOME) | 6,65 s (4,64 a 6,82) | 6,15 s (6,13 a 6,24) |
| `rsync -a` (não clona, grava os dados) | 13,64 s (13,58 a 15,30) | |
| Dolphin 26.08.3 | 326,72 s (250,82 a 360,33) | 1,54 s (1,18 a 1,71) |

O GT Files teve a melhor mediana na cópia, mas a faixa dele se cruza com a do `cp`: na melhor rodada o `cp` levou o mesmo tempo. Na exclusão o `rm` ficou à frente do GT Files na mediana, e a faixa do GT Files se cruza com a do Dolphin. O [registro do teste](docs/benchmark/README.pt-BR.md#gt-files-004-no-linux-09122026) tem todas as rodadas.

Em 08/12, com a versão 0.0.3 na mesma pasta, o GT Files tinha copiado em 1,13 s e excluído em 0,87 s, à frente do `cp` e do `rm` (1,42 s e 0,97 s). Em 09/12 todos os programas ficaram mais lentos, `cp` e `rm` inclusive, então os dois dias não se comparam número a número. Um teste direto do motor em 09/12 deu de 2,2 a 2,4 s para copiar e de 1,6 a 1,8 s para excluir, contra 3,1 s do `cp` e de 1,4 a 1,8 s do `rm` nos mesmos minutos. A série de 08/12 fica mais abaixo.

### No Windows

A versão para Windows (0.0.4) foi medida em 09/12/2026 numa máquina virtual com Windows Server 2025, copiando e excluindo 40.000 arquivos pequenos (313 MiB) que começam no disco virtual. O resultado depende muito de onde a cópia é gravada, então são duas séries, mediana de 3 rodadas cada:

**Destino no disco virtual (C:), o caso rápido:**

![Tempo para copiar 40.000 arquivos pequenos no Windows: GT Files 4,92 s, robocopy 9,03 s, Explorador 38,90 s](docs/benchmark/windows-copia.svg)

| Programa | Cópia | Exclusão |
|---|---:|---:|
| **GT Files 0.0.4** | **4,92 s** | **2,33 s** |
| `robocopy /MT:128` / `rd /s /q` | 9,03 s | 4,28 s |
| Explorador de Arquivos (o motor de cópia e exclusão dele, sem janela) | 38,90 s | 6,60 s |

**Destino numa pasta do PC compartilhada com a VM (Z:), o caso lento:**

![Tempo para copiar 40.000 arquivos pequenos para uma pasta compartilhada: Explorador 87,37 s, GT Files 93,43 s, robocopy a partir de 97,83 s](docs/benchmark/windows-z-copia.svg)

![Tempo para excluir 40.000 arquivos pequenos numa pasta compartilhada: rd 37,97 s, GT Files 38,03 s, Explorador 516,38 s](docs/benchmark/windows-z-exclusao.svg)

| Programa | Cópia | Exclusão |
|---|---:|---:|
| **GT Files 0.0.4** | 93,43 s | **38,03 s** |
| Explorador de Arquivos (o motor de cópia e exclusão dele, sem janela) | **87,37 s** | 516,38 s |
| `robocopy` (1 thread) / `rd /s /q` | 97,83 s | 37,97 s |
| `robocopy /MT:8`, `/MT:128`, `/MT:32` | 117,22 s, 123,60 s, 125,83 s | |

No disco virtual o GT Files copiou 7,9 vezes mais rápido que o Explorador e 1,8 vez mais rápido que o `robocopy` mais rápido. Na pasta compartilhada é a própria pasta que dita o ritmo (cada arquivo passa pela camada de compartilhamento da VM), então os programas ficam próximos: o Explorador copiou 6% mais rápido que o GT Files, o GT Files e o `rd` empataram na exclusão, e o Explorador levou 8,6 minutos para excluir, 13,6 vezes mais. Com quatro arquivos de 2 GiB todos terminam entre 1,75 e 2,5 s nos dois discos. Os números, o método e os limites estão no [registro do teste](docs/benchmark/README.pt-BR.md#gt-files-004-no-windows-09122026).

#### Contra o RustyFiles (0.0.11, 13/12/2026)

O [RustyFiles](https://github.com/gelenmedya/rustyfiles) é outro gerenciador de arquivos escrito em Rust, para Windows e macOS (a versão para Linux ainda não roda). O GT Files 0.0.11 e o RustyFiles foram medidos com as três massas de arquivos que o próprio README do RustyFiles usa, na mesma máquina virtual com Windows Server 2025, copiando dentro do disco virtual (C:) e depois excluindo a cópia de vez. Cada programa usou o próprio motor de cópia e de exclusão, sem a janela, e os dois se revezaram em cada uma das 3 rodadas:

![Tempo para copiar e excluir no Windows, GT Files 0.0.11 contra RustyFiles: 10.000 arquivos pequenos copiados em 1,24 s contra 1,84 s, 150 mídias em 1,08 s contra 1,13 s, um arquivo de 4,3 GB em 2,13 s contra 1,94 s](docs/benchmark/windows-contra-rustyfiles.svg)

| Arquivos | Cópia, GT Files | Cópia, RustyFiles | Exclusão, GT Files | Exclusão, RustyFiles |
|---|---:|---:|---:|---:|
| 10.000 arquivos pequenos (40 MB) | **1,24 s** | 1,84 s | 0,34 s | **0,33 s** |
| 150 mídias (3,3 GB) | **1,08 s** | 1,13 s | 0,21 s | **0,19 s** |
| Um arquivo de 4,3 GB | 2,13 s | **1,94 s** | 0,30 s | **0,26 s** |

O GT Files copiou os arquivos pequenos 1,5 vez mais rápido, os dois empataram nas mídias, e o RustyFiles foi 9% mais rápido no arquivo único grande e de 10 a 40 ms mais rápido em todas as exclusões. Os números comparam os dois programas entre si, não com os do README do RustyFiles: lá a cópia foi de um SSD para outro e a exclusão mandou os arquivos para a Lixeira, que o GT Files não tem. O RustyFiles foi compilado do código-fonte, no commit c1114dd, com o alvo `x86_64-pc-windows-gnu`, como o GT Files; o pacote oficial dele é compilado com MSVC. A abertura de pastas não foi comparada. Os números brutos estão em [`docs/benchmark/dados/windows-0.0.11-rustyfiles.csv`](docs/benchmark/dados/windows-0.0.11-rustyfiles.csv).

### A série de 08/12 (versão 0.0.3, Linux)

A mesma pasta, copiada e depois excluída em 08/12/2026 com o GT Files 0.0.3 e outros programas (mesmo disco, com clonagem, mediana de 3 rodadas, toda cópia conferida):

![Tempo para copiar a pasta: GT Files 1,13 s, cp 1,42 s, Nautilus 3,56 s, rsync 11,38 s, Dolphin 205,86 s](docs/benchmark/outros-programas.svg)

![Tempo para excluir a pasta: GT Files 0,87 s, rm 0,97 s, Dolphin 1,15 s, Nautilus 3,44 s](docs/benchmark/exclusao.svg)

| Programa | Cópia | Exclusão |
|---|---:|---:|
| **GT Files 0.0.3** | **1,13 s** | **0,87 s** |
| `cp -a` / `rm -rf` (comandos de terminal) | 1,42 s | 0,97 s |
| Nautilus 51.2 (Arquivos do GNOME) | 3,56 s | 3,44 s |
| `rsync -a` (não clona, grava os dados) | 11,38 s | |
| Dolphin 26.08.3 | 205,86 s | 1,15 s |

O GT Files foi o mais rápido de todos os programas medidos, na cópia e na exclusão, com a janela aberta e o progresso na tela. Na versão 0.0.2 o comando `cp` ainda era mais rápido (1,6 s contra 2,8 s); o [registro do teste](docs/benchmark/README.pt-BR.md#gt-files-003-contra-outros-programas-08122026) explica o que mudou e como cada programa foi cronometrado.

## O que mais deixa a cópia rápida

Além das threads, a cópia usa o que o kernel do Linux oferece: clonagem de blocos (`FICLONE`, em Btrfs, XFS e bcachefs), `copy_file_range` em blocos de 4 MiB, preservação de arquivos esparsos e publicação sem sobrescrever: um arquivo novo é gravado sem nome (`O_TMPFILE`) e só entra na pasta quando está completo (`linkat`); para substituir um arquivo, usa um nome temporário e `renameat2`. Um arquivo só aparece no destino quando está completo.

## Recursos

- **Explorador com abas**, barra de endereço editável (`Ctrl+L`), árvore de pastas, favoritos, painel de detalhes com prévia de texto e busca por digitação.
- **Lista virtualizada**, que continua fluida com milhões de itens.
- **Copiar, mover e colar** compatíveis com Dolphin, Nautilus e Thunar, arrastar e soltar, resolução de conflitos (substituir, manter os dois, cancelar) e **desfazer** com `Ctrl+Z`.
- **Pesquisa avançada** por nome (curingas, booleano, regex), conteúdo (literal, booleano, regex de tempo linear), datas e codificação, com busca dentro de DOCX, XLSX, PPTX e PDF.
- **Unidades e discos**: montar, desmontar, ejetar e desbloquear volumes LUKS, com autenticação pelo Polkit.
- **Rede**: descoberta de computadores na rede local e conexão a SMB, SFTP, NFS, FTP e WebDAV.
- **Compartilhar pastas** na rede pelo Samba, direto da janela Propriedades.
- **7-Zip**: extrair e compactar, com senha opcional.
- **Operações como administrador** quando a pasta exige.
- **Tema** claro, escuro ou o do sistema, e navegação que se adapta à largura da janela.
- **Idioma**: português ou inglês; por padrão, o mesmo do sistema.

O [manual](docs/MANUAL.pt-BR.md) explica cada recurso e traz a tabela de atalhos.

## Capturas de tela

| | |
|---|---|
| ![Explorador no tema claro](docs/images/02_explorador_claro.png) | ![Pesquisa avançada](docs/images/04_pesquisa_escuro.png) |
| ![Configurações](docs/images/03_configuracoes_claro.png) | ![Propriedades de uma unidade](docs/images/07_propriedades_unidade.png) |
| ![Janela estreita](docs/images/05_janela_estreita_claro.png) | ![Página Sobre](docs/images/06_sobre_escuro.png) |

## Compilar e executar

Requisitos: Rust estável recente (edição 2024), `clang`, `lld` e OpenGL (Mesa). A interface não depende de GTK nem de Qt.

```bash
git clone https://github.com/germanohs/gtfiles.git
```

```bash
cd gtfiles
```

```bash
cargo build --release
```

```bash
./target/release/GTFiles
```

- O arquivo `.cargo/config.toml` compila com `target-cpu=native`: o binário é otimizado para o processador da máquina que compilou e pode não rodar em processadores mais antigos.
- Cada `cargo build --release` incrementa o número da versão em `VERSION` e grava a data em `BUILD_DATE`. Para compilar sem gerar versão, use `GT_NO_BUMP=1 cargo build --release`.
- Na primeira execução o programa registra o ícone e o atalho no menu de aplicativos.
- Os programas opcionais (udisks2, samba, 7zip, poppler e outros) estão listados no [manual](docs/MANUAL.pt-BR.md#1-instalar-e-abrir).

Para rodar os testes:

```bash
cargo test
```

### Windows

A versão para Windows é compilada no Linux, com o alvo `x86_64-pc-windows-gnu` e o MinGW-w64 (`rustup target add x86_64-pc-windows-gnu`):

```bash
cargo build --release --target x86_64-pc-windows-gnu
```

O resultado é `target/x86_64-pc-windows-gnu/release/GTFiles.exe`, um arquivo só, sem instalador. Foi testado no Windows Server 2025; o Windows 10 e o 11 ainda não foram testados. A janela é desenhada com DirectX 12, então abre também em máquinas sem driver de vídeo. Na primeira vez ele cria um atalho no Menu Iniciar.

## Documentação

- [Manual do programa](docs/MANUAL.pt-BR.md)
- [Teste de cópia: método, números e como reproduzir](docs/benchmark/README.pt-BR.md)

Para quem for mexer no código: a interface usa o kit `src/fluent/` (cores, medidas e componentes no padrão WinUI 3). Componentes próprios do programa ficam em `src/fluent/extra.rs`.

## Licença

[MIT](LICENSE). As fontes de ícones Phosphor, em `assets/fonts/`, têm licenças próprias (MIT e Apache 2.0), incluídas na mesma pasta.
