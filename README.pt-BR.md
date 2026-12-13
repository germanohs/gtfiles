<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>Gerenciador de arquivos em Rust para Windows e Linux</strong></p>

[English](README.md) · **Português** · [v0.0.14](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14) · [Manual](docs/MANUAL.pt-BR.md) · [Desempenho](docs/benchmark/README.pt-BR.md) · [MIT](LICENSE)

Navegue por pastas em abas, copie arquivos em paralelo e pesquise dentro de milhares de fontes. Confira os trechos destacados e arraste o arquivo diretamente dos resultados para o editor.

## Baixar 0.0.14

| Plataforma | Download | Depois de extrair |
|---|---|---|
| Windows x64 | [GTFiles.exe · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-windows-x86_64.zip) | Abra `GTFiles.exe` |
| Linux x64 | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-linux-x86_64.tar.gz) | Execute `./GTFiles` |

[Código-fonte · ZIP](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-source.zip) · [SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/SHA256SUMS) · [Notas da versão](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14)

Os dois pacotes incluem manuais em português e inglês. O executável Windows foi compilado com MinGW-w64 e ainda precisa de teste interativo no Windows.

![Explorador com abas no tema escuro](docs/images/01_explorador_escuro.png)

## No dia a dia

| Tarefa | Como fazer |
|---|---|
| Ir para uma pasta | Clique no nome da pasta atual ou pressione `Ctrl+L` para selecionar o caminho completo. |
| Pesquisar em um projeto | Escolha texto literal, expressão regular ou consulta booleana. Pressione Enter em um campo de pesquisa. |
| Conferir ocorrências | Percorra a lista virtualizada, abra o arquivo ou copie o caminho pelo cabeçalho do resultado. |
| Enviar para outro aplicativo | Arraste para fora da janela no Windows, Wayland ou X11. Use `Ctrl+Shift+C` para copiar caminhos como texto. |
| Acompanhar transferências | Veja progresso, velocidade e tempo restante de operações simultâneas na página Operações. |

Também é possível pesquisar em documentos, compactar com 7-Zip e acessar compartilhamentos de rede. O [manual](docs/MANUAL.pt-BR.md) explica os atalhos, programas opcionais e diferenças entre plataformas.

## Novidades da 0.0.14

No Windows, arquivos de 1 GiB ou mais passam a ser copiados sem o cache do sistema, em blocos de 16 MiB. **Um arquivo de 4,3 GB copia em 0,93 s em vez de 1,77 s**, e excluir a cópia logo depois leva cerca de 1 ms em vez de 0,27 s, porque não sobra cache para descartar. Os arquivos menores seguem pelo caminho de antes: com muitos arquivos copiados em paralelo, o cache empatou ou ganhou.

### Windows: GT Files contra o Explorador, o robocopy e o RustyFiles

![Tempos de cópia e exclusão no Windows: GT Files 0.0.14 e 0.0.13, RustyFiles, Explorador de Arquivos e robocopy](docs/benchmark/v0.0.14/windows-pt.svg)

| Cópia no Windows | GT Files 0.0.14 | GT Files 0.0.13 | [RustyFiles](https://github.com/gelenmedya/rustyfiles) | Explorador | `robocopy /MT:128` |
|---|---:|---:|---:|---:|---:|
| 10.000 arquivos pequenos (40 MB) | **1,16 s** | 1,22 s | 1,72 s | 9,15 s | 1,55 s |
| 150 mídias (3,3 GB) | 0,32 s | 0,33 s | 0,46 s | 0,83 s | **0,31 s** |
| Um arquivo de 1,5 GB | **0,33 s** | 0,47 s | **0,33 s** | 0,35 s | **0,33 s** |
| Um arquivo de 4,3 GB | **0,93 s** | 1,77 s | 1,35 s | 1,38 s | 1,39 s |

O GT Files copiou os arquivos pequenos 7,9 vezes mais rápido que o Explorador e 1,3 vez mais rápido que o `robocopy` com 128 threads. Nas mídias e no arquivo de 1,5 GB, GT Files, RustyFiles e `robocopy` ficam a até 0,02 s um do outro. Máquina virtual com Windows Server 2025, cópia dentro do mesmo disco virtual e depois exclusão definitiva da cópia. Cada programa rodou sem janela, em ordem alternada; o Explorador rodou pelo próprio motor de cópia (`IFileOperation`, que o Copiar e Colar chamam), sem perguntas. Mediana de 5 rodadas, 9 nos dois arquivos grandes. O RustyFiles foi compilado do código-fonte, no commit c1114dd, com o mesmo alvo MinGW-w64. Discos reais, HDs e pen drives não foram testados. [Tempos de exclusão e dados brutos](docs/benchmark/README.pt-BR.md#windows--0014)

### Linux: GT Files contra cp, rsync, Nautilus e Dolphin

![Tempos de cópia e exclusão da pasta Fontes no Linux: GT Files, cp, rsync, rm, Nautilus e Dolphin](docs/benchmark/v0.0.14/linux-pt.svg)

| Pasta Fontes, 123.966 arquivos (3,6 GB) | Cópia | Exclusão |
|---|---:|---:|
| **GT Files 0.0.14** | **1,20 s** | **1,27 s** |
| `cp -a` / `rm -rf` | 1,54 s | 1,37 s |
| Nautilus | 3,53 s | 6,22 s |
| `rsync -a` | 8,77 s | |
| Dolphin | 247,95 s | 1,34 s |

Mesmo NVMe com Btrfs, então todos os programas, menos o `rsync`, clonaram os blocos em vez de gravar 3,6 GB. Cache de leitura quente, mediana de 3 rodadas com a ordem trocando a cada rodada, numa sessão privada com tela virtual do KWin. Toda cópia foi conferida: byte a byte na primeira rodada e por contagem e tamanho nas outras. Na exclusão os tempos ficam próximos: GT Files, Dolphin e `rm` ficam a até 0,1 s um do outro. [Dados brutos](docs/benchmark/README.pt-BR.md#linux--0014)

## Novidades da 0.0.13

Cada leitor reúne seus resultados em paralelo e reaproveita a primeira ocorrência para montar prévias curtas. Em processadores híbridos compatíveis no Linux, cópias grandes no mesmo volume Btrfs dão preferência aos núcleos de desempenho.

**104.545 arquivos por segundo** no teste de cópia local. A mediana caiu de 1,402 s para 1,186 s em 123.966 arquivos que somam 3,61 GB. A 0.0.13 terminou primeiro em sete dos oito pares de rodadas.

![Tempos de cópia e pesquisa no Linux](docs/benchmark/v0.0.13/tempos.png)

Linux com Intel Core i9-14900HX e Samsung 9100 PRO. Oito rodadas por versão após aquecimento, em ordem alternada. A cópia no mesmo volume Btrfs pode usar reflink. A pesquisa usou 32 leitores, sem índice. As pequenas diferenças de busca variaram entre rodadas.

Em projetos com codificações mistas, prefira **Auto (UTF-8 → ISO-8859-1)**. A busca por `cod-estabel` encontrou 176.824 linhas nesse modo e 9.902 no estrito. Compare os tempos dentro do mesmo modo.

[Tabelas, gráficos por número de threads, testes do SSD e histórico](docs/benchmark/README.pt-BR.md)

## Interface

| Pesquisa avançada | Configurações de desempenho |
|---|---|
| ![Pesquisa](docs/images/04_pesquisa_escuro.png) | ![Configurações](docs/images/08_desempenho_threads.png) |

## Compilar a partir dos fontes

No Linux, instale Rust estável, Clang, LLD e as bibliotecas de desenvolvimento OpenGL. Os comandos abaixo preservam o número da versão.

```bash
git clone --branch v0.0.14 https://github.com/germanohs/gtfiles.git
cd gtfiles
cargo test --locked
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

A compilação local Linux é otimizada para a CPU da máquina. Para gerar o Windows x64 a partir do Linux, instale o MinGW-w64 e execute os comandos abaixo.

```bash
rustup target add x86_64-pc-windows-gnu
GT_NO_BUMP=1 cargo build --release --locked --target x86_64-pc-windows-gnu
```

## Licença

[MIT](LICENSE) · [Phosphor Icons · MIT](assets/fonts/LICENSE-MIT) · [Apache 2.0](assets/fonts/LICENSE-APACHE)
