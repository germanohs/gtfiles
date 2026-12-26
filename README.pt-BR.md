<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>Gerenciador de arquivos em Rust para Windows e Linux</strong></p>

[English](README.md) · **Português** · [v2.0.0](https://github.com/germanohs/gtfiles/releases/tag/v2.0.0) · [Manual](docs/MANUAL.pt-BR.md) · [Desempenho](docs/benchmark/README.pt-BR.md) · [MIT](LICENSE)

O GT Files roda no **Windows e no Linux (Wayland)**. No macOS e no X11, use as [versões anteriores](#macos-e-x11). Navegue por pastas em abas, copie e exclua arquivos em paralelo e pesquise no conteúdo de milhares de arquivos.

**Baixar GT Files 2.0.0 (pré-lançamento)** · [Windows x64](https://github.com/germanohs/gtfiles/releases/download/v2.0.0/GTFiles-2.0.0-windows-x86_64.zip) · [Linux x64](https://github.com/germanohs/gtfiles/releases/download/v2.0.0/GTFiles-2.0.0-linux-x86_64.tar.gz) · [macOS 12+ · Apple Silicon e Intel · 0.0.17](https://github.com/germanohs/gtfiles/releases/download/v0.0.17/GTFiles-0.0.17-macos-universal.zip)

**Novidades da 2.0.0** · Interface nova, com colunas que mudam de lugar e de largura. [Ver mudanças](#novidades-da-200)

![GT Files 2.0.0 em português, com três abas abertas e o painel de detalhes](docs/images/01_explorador_escuro.pt-BR.png)

**Nesta página** · [Baixar](#baixar-200) · [Novidades](#novidades-da-200) · [Desempenho](#desempenho) · [Funções](#funções) · [Atalhos](#atalhos-de-teclado) · [Plataformas](#recursos-por-plataforma) · [Compilar](#compilar-a-partir-do-código-fonte)

## Baixar 2.0.0

A versão 2.0.0 é um pré-lançamento. A versão estável mais recente é a [0.0.20](https://github.com/germanohs/gtfiles/releases/tag/v0.0.20).

| Plataforma | Download | Depois de extrair |
|---|---|---|
| Windows x64 | [GTFiles.exe · ZIP](https://github.com/germanohs/gtfiles/releases/download/v2.0.0/GTFiles-2.0.0-windows-x86_64.zip) | Abra `GTFiles.exe` |
| Linux x64 · Wayland · glibc 2.35+ | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v2.0.0/GTFiles-2.0.0-linux-x86_64.tar.gz) | Execute `./GTFiles` |
| macOS 12+ · Universal (0.0.17) | [GT Files.app · ZIP universal](https://github.com/germanohs/gtfiles/releases/download/v0.0.17/GTFiles-0.0.17-macos-universal.zip) | Extraia e consulte o [guia para macOS](docs/macOS.md) |

[SHA-256](https://github.com/germanohs/gtfiles/releases/download/v2.0.0/SHA256SUMS) · [Notas da versão](https://github.com/germanohs/gtfiles/releases/tag/v2.0.0) · [Código-fonte · ZIP](https://github.com/germanohs/gtfiles/releases/download/v2.0.0/GTFiles-2.0.0-source.zip)

Os pacotes de Windows e Linux incluem os manuais em português e inglês. O executável do Windows foi compilado com MinGW-w64 no Linux e não foi executado no Windows. O aplicativo para macOS tem assinatura ad hoc e não tem notarização da Apple.

## Novidades da 2.0.0

- **Interface nova.** As janelas, os menus e os diálogos foram refeitos com o [Rune](https://github.com/anomalyco/rune). As Configurações continuam com os temas claro e escuro, a cor de destaque e o idioma, e o seu arquivo de preferências continua valendo.
- **Colunas.** Arraste um título para mudar a coluna de lugar e uma divisória para mudar a largura, na lista de arquivos e nos resultados da pesquisa. Pelo teclado, chegue aos títulos com `Tab`, escolha um com as setas, ordene com `Enter` e veja as outras opções com `Shift+F10`.
- **Ordenação.** No primeiro clique, a lista mostra os arquivos maiores primeiro, as datas mais recentes primeiro ou os nomes de A a Z.
- **Resultados da pesquisa.** O local começa na pasta pesquisada, e os arquivos de mesmo nome ficam sempre na mesma ordem.
- **O que saiu.** A versão 2 não tem o backup no Google Drive, não abre no X11 e não tem pacote para macOS.
- **CPU e memória.** Ao abrir uma pasta com 100 mil arquivos no Linux, o GT Files usou 600 ms de CPU nos três primeiros segundos, ante 350 ms na 0.0.20. A memória residente passou de 185 para 253 MiB. [Detalhes do teste](docs/benchmark/README.pt-BR.md#abertura-no-wayland)

## Desempenho

### Linux · Melhorias da 0.0.15

| Operação | Antes | Depois | Redução do tempo |
|---|---:|---:|---:|
| Preparar 1.000 caminhos na mesma pasta | 133,873 ms | 0,335 ms | 99,7% |
| Filtrar 100 mil nomes por `*.txt` | 3,395 ms | 0,654 ms | 80,7% |
| Ordenar 100 mil itens por localização | 44,797 ms | 20,257 ms | 54,8% |
| Montar 199.999 linhas de resultados | 42,141 ms | 21,229 ms | 49,6% |

Medianas de cinco execuções com dados sintéticos no Linux, sem interface e com otimizações para a CPU local. A comparação usa o código de `c23c9a3` e a revisão incorporada à 0.0.15. Os tempos de listagem, cópia e exclusão ficaram próximos dos anteriores. [Método e limites](docs/benchmark/estudos/revisao-2026-12-18.md) · [Dados por rodada](docs/benchmark/estudos/revisao-2026-12-18.csv)

As comparações com outros gerenciadores de arquivos nas três seções seguintes foram feitas com a **0.0.14**.

### macOS · GT Files e Finder

Para copiar **10.000 arquivos de 4 KiB** no mesmo volume APFS, o GT Files levou **75,8% menos tempo** que o Finder. Entre volumes, as medianas foram **2.415 ms** no GT Files e **3.023 ms** no Finder.

![Cópia de arquivos pequenos no GT Files e no Finder](docs/benchmark/v0.0.14/macos-small-pt.svg)

Medianas de seis rodadas alternadas em uma VM Intel com Sonoma 14.8.9. No mesmo volume, o APFS pode clonar blocos. O segundo volume era uma imagem no mesmo disco virtual. [Método e resultados](docs/benchmark/README.pt-BR.md#macos--0014)

**Arquivo de 1 GiB entre volumes.** O Finder levou 818,5 ms e o GT Files 824,5 ms. [Ver gráfico](docs/benchmark/v0.0.14/macos-large-pt.svg)

**Pesquisa por conteúdo.** Em 10.000 arquivos de texto, os dois comandos retornaram os mesmos 100 caminhos. O GT Files leu o conteúdo em **33,92 ms** e o Spotlight consultou o índice já pronto em **120,34 ms**. [Gráfico da busca](docs/benchmark/v0.0.14/macos-search-pt.svg)

### Windows: contra o Explorador, o robocopy e o RustyFiles

![Tempos de cópia e exclusão no Windows: GT Files 0.0.14 e 0.0.13, RustyFiles, Explorador de Arquivos e robocopy](docs/benchmark/v0.0.14/windows-pt.svg)

| Cópia no Windows | GT Files 0.0.14 | GT Files 0.0.13 | [RustyFiles](https://github.com/gelenmedya/rustyfiles) | Explorador | `robocopy /MT:128` |
|---|---:|---:|---:|---:|---:|
| 10.000 arquivos pequenos (40 MB) | **1,16 s** | 1,22 s | 1,72 s | 9,15 s | 1,55 s |
| 150 mídias (3,3 GB) | 0,32 s | 0,33 s | 0,46 s | 0,83 s | **0,31 s** |
| Um arquivo de 1,5 GB | **0,33 s** | 0,47 s | **0,33 s** | 0,35 s | **0,33 s** |
| Um arquivo de 4,3 GB | **0,93 s** | 1,77 s | 1,35 s | 1,38 s | 1,39 s |

- **Arquivos pequenos:** 7,9 vezes mais rápido que o Explorador e 1,3 vez mais rápido que o `robocopy` com 128 threads.
- **Arquivo de 4,3 GB:** cerca de 1,5 vez mais rápido que o Explorador, o `robocopy` e o RustyFiles. Excluir essa cópia logo depois leva cerca de 1 ms, contra 0,27 s a 0,30 s nos outros.
- **Onde empata:** nas mídias e no arquivo de 1,5 GB, GT Files, RustyFiles e `robocopy` ficam a até 0,02 s um do outro.

Máquina virtual com Windows Server 2025, cópia dentro do mesmo disco virtual e depois exclusão definitiva da cópia. Cada programa rodou sem janela, em ordem alternada. O Explorador rodou pelo próprio motor de cópia (`IFileOperation`, que o Copiar e Colar chamam), sem perguntas. Mediana de 5 rodadas, 9 nos dois arquivos grandes. O RustyFiles foi compilado do código-fonte, no commit c1114dd, com o mesmo alvo MinGW-w64. Discos reais, HDs e pen drives não foram testados. [Tempos de exclusão e dados brutos](docs/benchmark/README.pt-BR.md#windows--0014)

### Linux: contra cp, rsync, Nautilus e Dolphin

![Tempos de cópia e exclusão da pasta Fontes no Linux: GT Files, cp, rsync, rm, Nautilus e Dolphin](docs/benchmark/v0.0.14/linux-pt.svg)

| Pasta Fontes, 123.966 arquivos (3,6 GB) | Cópia | Exclusão |
|---|---:|---:|
| **GT Files 0.0.14** | **1,20 s** | **1,27 s** |
| `cp -a` / `rm -rf` | 1,54 s | 1,37 s |
| Nautilus | 3,53 s | 6,22 s |
| `rsync -a` | 8,77 s | |
| Dolphin | 247,95 s | 1,34 s |

- **Cópia:** 1,3 vez mais rápido que o `cp`, 2,9 vezes mais rápido que o Nautilus e 7,3 vezes mais rápido que o `rsync`. O Dolphin levou mais de 4 minutos.
- **Exclusão:** 4,9 vezes mais rápido que o Nautilus. GT Files, Dolphin e `rm` ficam a até 0,1 s um do outro.

Intel Core i9-14900HX, Samsung 9100 PRO com Btrfs. Todos os programas, menos o `rsync`, clonaram os blocos em vez de gravar 3,6 GB. Cache de leitura quente, mediana de 3 rodadas com a ordem trocando a cada rodada, numa sessão privada com tela virtual do KWin. Toda cópia foi conferida: byte a byte na primeira rodada e por contagem e tamanho nas outras. [Dados brutos](docs/benchmark/README.pt-BR.md#linux--0014)

A [página de desempenho](docs/benchmark/README.pt-BR.md) traz também os tempos de pesquisa, o efeito do número de threads, os testes do SSD e as séries das versões anteriores.

## Funções

### Navegar

- **Abas.** Cada aba é uma pasta. As abas abertas são lembradas ao fechar o programa.
- **Barra de endereço** com o caminho em partes clicáveis. `Ctrl+L` edita o caminho inteiro. O campo aceita também `smb://`, `\\servidor\pasta`, `sftp://`, `nfs://`, `ftp://` e `dav://`.
- **Painel esquerdo** com a árvore de pastas, os favoritos, os discos do computador e a rede.
- **Lista de arquivos** com as colunas Nome, Modificado em, Tipo e Tamanho. Clique no título para ordenar, arraste-o para mudar a coluna de lugar e arraste as divisórias para mudar a largura. As pastas ficam antes dos arquivos.
- **Painel de detalhes** à direita, com as informações do item selecionado e uma prévia de arquivos de texto.
- **Barra de status** com a quantidade de itens, o tamanho total, a seleção e o tempo de leitura da pasta.
- **Histórico:** voltar, avançar e pasta acima, também pelos botões laterais do mouse.
- **Ir até um item pelo nome:** digite o começo do nome com a lista em foco.
- **Favoritos:** fixe qualquer pasta no painel esquerdo.
- **Arquivos ocultos:** `Ctrl+H` mostra ou esconde.

### Copiar, mover e colar

- **Área de transferência do sistema.** O que você copia no Explorador do Windows, no Dolphin, no Nautilus ou no Thunar pode ser colado no GT Files, e o contrário também.
- **Copiar para… e Mover para…** abrem um seletor de pasta. **Colar dentro desta pasta** cola numa pasta sem abri-la.
- **Arrastar dentro da janela** para uma pasta da lista, do painel esquerdo ou da barra de endereço. No mesmo disco o arrasto move; entre discos ele copia. `Ctrl` força copiar e `Shift` força mover.
- **Arrastar para outro aplicativo.** Arraste um arquivo para fora da janela e solte no editor, no navegador ou em outra pasta. Funciona no Windows e no Wayland, inclusive a partir dos resultados da pesquisa.
- **Receber arquivos** arrastados de outro programa.
- **Nomes repetidos.** Antes de começar, o programa pergunta: substituir, manter os dois ou cancelar.
- **Cópia em paralelo.** Primeiro o inventário completo da origem, depois a execução com vários arquivos ao mesmo tempo. Um arquivo só aparece no destino quando está completo.
- **O que é preservado:** datas, permissões, atributos estendidos e arquivos esparsos no Linux; datas, atributos e fluxos alternativos de dados no Windows.
- **Clonagem de blocos** pode acelerar as cópias em volumes compatíveis com Btrfs, XFS e bcachefs no Linux.
- **Gravação contínua no Linux** é opcional. Em [Configurações → Desempenho](docs/MANUAL.pt-BR.md#9-operações-e-desempenho), você pode antecipar a gravação e esperar pela sincronização dos dados em arquivos locais a partir de 32 MiB.
- **Arquivos grandes no Windows:** a partir de 1 GiB, a cópia não passa pelo cache do sistema.
- **Mover entre discos:** a origem só é apagada depois que tudo foi copiado sem erro.
- **Acesso de administrador.** No Windows e no Linux, é possível solicitar permissão para copiar e excluir em pastas protegidas. O Linux também permite mover como administrador.

### Criar, renomear, excluir e desfazer

- **Nova pasta** (`Ctrl+Shift+N`) e **novo arquivo vazio**.
- **Renomear** com `F2`.
- **Excluir** com `Delete`. A exclusão é permanente, sem lixeira, e sempre pede confirmação.
- **Desfazer** com `Ctrl+Z`: renomear, criar, mover e copiar. Exclusões não podem ser desfeitas.

### Buscar e pesquisar

![Pesquisa avançada com os trechos encontrados em destaque](docs/images/04_pesquisa_escuro.png)

- **Busca rápida** (`Ctrl+F`): filtra a pasta atual pelo nome enquanto você digita, com a opção de incluir as subpastas.
- **Pesquisa avançada** (`Ctrl+Shift+F`) por nome, conteúdo e datas.
- **Nome** em três modos: curingas (`*.rs; *.toml`), booleano (`relatorio AND 2025`) ou expressão regular.
- **Conteúdo** em três modos: texto literal, booleano ou expressão regular. A expressão regular tem tempo linear e não trava com padrões maliciosos.
- **Codificação:** Auto (UTF-8 → ISO-8859-1), UTF-8, ISO-8859-1, Windows-1252 ou IBM850. Útil em projetos que misturam arquivos antigos e novos.
- **Dentro de documentos:** DOCX, XLSX, PPTX e PDF.
- **Filtros:** subpastas, maiúsculas e minúsculas, palavra inteira, arquivos ocultos e intervalos de data de modificação, criação e acesso.
- **Resultados** com o trecho encontrado em destaque. Em cada linha você abre o arquivo, abre a pasta já com o arquivo selecionado, copia o caminho ou arrasta o arquivo para o editor.
- **Exportar** os resultados, com as linhas encontradas ou só a lista de caminhos.
- **Salvar a lista de uma pasta** em texto, com tudo o que existe nela e nas subpastas.
- **Índice local opcional** (Linux): acelera pesquisas repetidas de texto literal na mesma árvore de código.

### Acompanhar as operações

- **Página Operações** com cada cópia, movimentação, exclusão e compactação: percentual, arquivos e bytes processados, velocidade, arquivos por segundo e tempo restante.
- **Várias operações ao mesmo tempo**, cada uma com o próprio botão de cancelar.
- **Lista de ocorrências** com os arquivos que não puderam ser copiados ou excluídos.
- **Threads ajustáveis** de 1 a 64 para o inventário e para a execução, com três perfis prontos: Padrão, HD/USB e NVMe máximo.

![Ajustes de desempenho com os perfis de threads](docs/images/08_desempenho_threads.png)

### Unidades, rede e compartilhamento

- **Este computador:** discos, partições e unidades USB, com espaço usado e livre.
- **Ejetar com segurança** uma unidade removível.
- **Montar e desmontar** (Linux), inclusive volumes criptografados com LUKS. A senha nunca é gravada em disco. No Windows o próprio sistema monta as unidades.
- **Rede:** computadores encontrados na rede local e atalhos salvos.
- **Conectar a servidor** por SMB nos dois sistemas e, no Linux, também por SFTP, NFS, FTP e WebDAV. As senhas não são gravadas.
- **Compartilhar uma pasta** na rede local pelo Samba (Linux), com acesso de convidados e permissão por usuário.

### Compactar e extrair

- **Extrair aqui** e **Extrair para pasta com o nome do arquivo**.
- **Compactar** em 7z, zip, tar, gz ou xz, com nível de Armazenar a Ultra, senha opcional e nomes de arquivos criptografados. Usa o 7-Zip, com todos os núcleos.

### Propriedades

- **Arquivo ou pasta:** local, tamanho, espaço ocupado, datas, permissões e dono. O tamanho de uma pasta é calculado em paralelo e pode ser interrompido.
- **Vários itens:** os totais da seleção.
- **Unidade:** capacidade, espaço usado e livre, sistema de arquivos e criptografia.

### Terminal e projetos Rust

- **Abrir o terminal** na pasta atual com `Shift+F4`.
- **Comandos do cargo** no menu de contexto de pastas com `Cargo.toml`: build, run, check, test, clippy, clean e update, com a saída ao vivo no terminal. Você escolhe quais aparecem.

### Aparência e configurações

- **Tema** claro, escuro ou o do sistema, com a cor de destaque à sua escolha.
- **Idioma** português, inglês ou o do sistema.
- **Janela adaptável:** a navegação se recolhe em janelas médias e estreitas.
- **Colunas, altura das linhas e painel de detalhes** configuráveis.
- **Tamanho da janela** lembrado. A posição também, no Windows e, com uma regra de janela, no KDE Plasma.
- **Sem botão Salvar:** toda opção vale na hora.

| Tema claro | Janela estreita |
|---|---|
| ![Explorador no tema claro](docs/images/02_explorador_claro.png) | ![Janela estreita com a navegação recolhida](docs/images/05_janela_estreita_claro.png) |

## Atalhos de teclado

| Atalho | Ação |
|---|---|
| `Enter` | abrir o item selecionado |
| `Backspace`, `Alt+↑` | pasta acima |
| `Alt+←`, `Alt+→` | voltar e avançar |
| `F5` | atualizar |
| `Ctrl+L` | editar o endereço |
| `Ctrl+F`, `Ctrl+Shift+F` | busca rápida, pesquisa avançada |
| `Ctrl+T`, `Ctrl+W`, `Ctrl+Tab` | nova aba, fechar aba, próxima aba |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | copiar, recortar, colar |
| `Ctrl+Shift+C` | copiar os caminhos como texto |
| `Ctrl+Z` | desfazer |
| `Ctrl+A` | selecionar tudo |
| `Ctrl+Shift+N`, `F2`, `Delete` | nova pasta, renomear, excluir |
| `Alt+Enter` | propriedades |
| `Ctrl+H` | mostrar ou esconder arquivos ocultos |
| `Shift+F4` | abrir o terminal na pasta atual |
| `Ctrl+,` | configurações |

O [manual](docs/MANUAL.pt-BR.md) explica cada função em detalhe, os programas opcionais e os limites conhecidos.

## Recursos por plataforma

| Recurso | Windows | Linux |
|---|---|---|
| Navegar, copiar, mover, excluir, pesquisar | sim | sim |
| Compactar e extrair | 7-Zip | 7-Zip |
| Arrastar para outro aplicativo | sim | sim |
| Cópia de arquivos grandes sem o cache do sistema | a partir de 1 GiB | — |
| Clonagem de blocos | não | Btrfs, XFS, bcachefs |
| Montar unidades | automático | sim, inclusive LUKS |
| Conectar a servidor | SMB | SMB, SFTP, NFS, FTP e WebDAV |
| Compartilhar pasta pelo Samba | não | sim |
| Índice local de pesquisa | não | sim |

No Linux, alguns recursos usam programas opcionais: `udisks2` para montar unidades, `avahi` e `smbclient` para a rede, `samba` para compartilhar, `7zip` para compactar e `poppler` para pesquisar em PDF. A [lista completa](docs/MANUAL.pt-BR.md#1-instalar-e-abrir) está no manual.

### macOS e X11

A versão 2 não tem pacote para macOS e não abre em sessões X11. No macOS, use o [GT Files 0.0.17](https://github.com/germanohs/gtfiles/releases/tag/v0.0.17). No X11, use o [GT Files 0.0.20](https://github.com/germanohs/gtfiles/releases/tag/v0.0.20), que também tem o backup no Google Drive.

![GT Files 0.0.15 no macOS, com a pasta de ícones selecionada e o painel de detalhes aberto](docs/images/09_macos.png)

A versão 0.0.15 passou em [105 testes por arquitetura](https://github.com/germanohs/gtfiles/actions/runs/50372661207) no macOS 15. A janela acima foi aberta no Apple Silicon depois da verificação da assinatura do aplicativo extraído. **A exclusão é permanente.** [Guia de instalação](docs/macOS.md)

## Compilar a partir do código-fonte

Para macOS, use a tag `v0.0.17` e siga as [instruções de compilação universal](docs/macOS.md#compilar-no-mac).

No Linux, instale Rust estável, Clang e LLD. Os comandos abaixo preservam o número da versão.

```bash
git clone --branch v2.0.0 https://github.com/germanohs/gtfiles.git
cd gtfiles
cargo test --locked
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

O pacote Linux publicado usa o alvo x86-64 genérico. A compilação local usa as instruções da CPU do próprio computador. No Linux, [`scripts/release/build.sh`](scripts/release/build.sh) gera os executáveis publicados para Linux e Windows. Para gerar o executável Windows x64 a partir do Linux, instale o MinGW-w64 e execute os comandos abaixo.

```bash
rustup target add x86_64-pc-windows-gnu
GT_NO_BUMP=1 cargo build --release --locked --target x86_64-pc-windows-gnu
```

## Licença

[MIT](LICENSE) · [Rune · MIT](https://github.com/anomalyco/rune/blob/592a9dfbd56a684ea8912e29e75b09eeeff8ecc9/LICENSE) · [IBM Plex Sans · OFL 1.1](vendor/kit-rune/assets/fonts/IBMPlexSans-LICENSE.txt) · [Inter · OFL 1.1](https://github.com/anomalyco/rune/blob/592a9dfbd56a684ea8912e29e75b09eeeff8ecc9/crates/rune-text-fonts/assets/Inter-LICENSE.txt) · [Phosphor Icons · MIT](vendor/kit-rune/assets/Phosphor-LICENSE.txt)
