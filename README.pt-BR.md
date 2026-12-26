<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>Gerenciador de arquivos em Rust para Linux</strong></p>

[English](README.md) · **Português** · [v2.0.1](https://github.com/germanohs/gtfiles/releases/tag/v2.0.1) · [Manual](docs/MANUAL.pt-BR.md) · [Desempenho](docs/benchmark/README.pt-BR.md) · [MIT](LICENSE)

O GT Files roda no **Linux (Wayland)**. Navegue por pastas em abas, copie e exclua arquivos em paralelo e pesquise no conteúdo de milhares de arquivos.

**Baixar GT Files 2.0.1** · [Linux x64](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-linux-x86_64.tar.gz)

**Novidades da 2.0.1** · Duplique arquivos e pastas pelo botão direito ou limite as cópias em paralelo com o perfil Maquina DEV. [Ver mudanças](#novidades-da-201)

![GT Files em português, com três abas abertas e o painel de detalhes](docs/images/01_explorador_escuro.pt-BR.png)

**Nesta página** · [Baixar](#baixar-201) · [Novidades](#novidades-da-201) · [Desempenho](#desempenho) · [Funções](#funções) · [Atalhos](#atalhos-de-teclado) · [Requisitos](#requisitos) · [Compilar](#compilar-a-partir-do-código-fonte)

## Baixar 2.0.1

Para conferir o download, coloque o arquivo `SHA256SUMS` na mesma pasta do pacote e execute `sha256sum --check --ignore-missing SHA256SUMS`. Em seguida, extraia o pacote em uma pasta nova.

| Plataforma | Download | Depois de extrair |
|---|---|---|
| Linux x64 · Wayland · glibc 2.35+ | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-linux-x86_64.tar.gz) | Execute `./GTFiles` |

[SHA-256](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/SHA256SUMS) · [Notas da versão](https://github.com/germanohs/gtfiles/releases/tag/v2.0.1) · [Código-fonte · ZIP](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-source.zip)

O pacote Linux inclui os manuais em português e inglês.

## Novidades da 2.0.1

- **Duplicar** cria uma cópia ao lado de cada original no Explorador, na árvore de pastas e nos resultados da pesquisa. O comando preserva a área de transferência. Use `Ctrl+Z` no Explorador para desfazer o lote.
- **[Maquina DEV](docs/MANUAL.pt-BR.md#maquina-dev)** limita as tarefas simultâneas de cópia e exclusão para deixar recursos livres durante compilações.
- **Listas e pesquisa.** O GT Files exibe o primeiro quadro de listas grandes mais rápido, responde mais cedo à roda do mouse e ordena resultados com menos trabalho. [Medições durante o desenvolvimento](docs/benchmark/estudos/usabilidade-desempenho-2026-12-26.md)
- **Plataforma.** A versão 2.0.1 é exclusiva para Linux com Wayland. Para X11, consulte a [versão anterior](#x11).

### Para quem vem da 0.0.20

- **Interface nova.** As janelas, os menus e os diálogos foram refeitos com o [Rune](https://github.com/anomalyco/rune). As Configurações continuam com os temas claro e escuro, a cor de destaque e o idioma, e o seu arquivo de preferências continua valendo.
- **Colunas.** Arraste um título para mudar a coluna de lugar e uma divisória para mudar a largura, na lista de arquivos e nos resultados da pesquisa. Pelo teclado, chegue aos títulos com `Tab`, escolha um com as setas, ordene com `Enter` e veja as outras opções com `Shift+F10`.
- **Ordenação.** No primeiro clique, a lista mostra os arquivos maiores primeiro, as datas mais recentes primeiro ou os nomes de A a Z.
- **Resultados da pesquisa.** O local começa na pasta pesquisada, e os arquivos de mesmo nome ficam sempre na mesma ordem.
- **CPU e memória.** Ao abrir uma pasta com 100 mil arquivos no Linux, o GT Files 2.0.0 usou 600 ms de CPU nos três primeiros segundos, ante 350 ms na 0.0.20. A memória residente passou de 185 para 253 MiB. [Detalhes do teste](docs/benchmark/README.pt-BR.md#abertura-no-wayland)

## Desempenho

### Linux · Melhorias da 0.0.15

| Operação | Antes | Depois | Redução do tempo |
|---|---:|---:|---:|
| Preparar 1.000 caminhos na mesma pasta | 133,873 ms | 0,335 ms | 99,7% |
| Filtrar 100 mil nomes por `*.txt` | 3,395 ms | 0,654 ms | 80,7% |
| Ordenar 100 mil itens por localização | 44,797 ms | 20,257 ms | 54,8% |
| Montar 199.999 linhas de resultados | 42,141 ms | 21,229 ms | 49,6% |

Medianas de cinco execuções com dados sintéticos no Linux, sem interface e com otimizações para a CPU local. A comparação usa o código de `c23c9a3` e a revisão incorporada à 0.0.15. Os tempos de listagem, cópia e exclusão ficaram próximos dos anteriores. [Método e limites](docs/benchmark/estudos/revisao-2026-12-18.md) · [Dados por rodada](docs/benchmark/estudos/revisao-2026-12-18.csv)

A comparação a seguir usa o GT Files **0.0.14**.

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

- **Área de transferência do sistema.** O que você copia no Dolphin, no Nautilus ou no Thunar pode ser colado no GT Files, e o contrário também.
- **Copiar para… e Mover para…** abrem um seletor de pasta. **Colar dentro desta pasta** cola numa pasta sem abri-la.
- **Arrastar dentro da janela** para uma pasta da lista, do painel esquerdo ou da barra de endereço. No mesmo disco o arrasto move; entre discos ele copia. `Ctrl` força copiar e `Shift` força mover.
- **Arrastar para outro aplicativo.** Arraste um arquivo para fora da janela e solte no editor, no navegador ou em outra pasta. Também funciona nos resultados da pesquisa.
- **Receber arquivos** arrastados de outro programa.
- **Nomes repetidos.** Antes de começar, o programa pergunta: substituir, manter os dois ou cancelar.
- **Cópia em paralelo.** Primeiro o inventário completo da origem, depois a execução com vários arquivos ao mesmo tempo. Um arquivo só aparece no destino quando está completo.
- **Metadados.** O programa preserva datas, permissões, atributos estendidos de usuário e arquivos esparsos nos sistemas de arquivos compatíveis.
- **Clonagem de blocos** pode acelerar as cópias em volumes compatíveis com Btrfs, XFS e bcachefs no Linux.
- **Gravação contínua no Linux** é opcional. Em [Configurações → Desempenho](docs/MANUAL.pt-BR.md#9-operações-e-desempenho), você pode antecipar a gravação e esperar pela sincronização dos dados em arquivos locais a partir de 32 MiB.
- **Mover entre discos:** a origem só é apagada depois que tudo foi copiado sem erro.
- **Acesso de administrador.** O Polkit pode solicitar autorização para copiar, mover e excluir arquivos em pastas protegidas.

### Criar, renomear, excluir e desfazer

- **Nova pasta** (`Ctrl+Shift+N`) e **novo arquivo vazio**.
- **Duplicar** no menu do botão direito cria uma cópia de cada arquivo ou pasta ao lado do original. O GT Files escolhe um nome livre e preserva a área de transferência.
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
- **Threads ajustáveis** de 1 a 64 para o inventário e a execução. Escolha Padrão, HD/USB, [Maquina DEV](docs/MANUAL.pt-BR.md#maquina-dev) ou NVMe máximo.

![Ajustes de desempenho com os perfis de threads](docs/images/08_desempenho_threads_pt-BR.png)

### Unidades, rede e compartilhamento

- **Este computador:** discos, partições e unidades USB, com espaço usado e livre.
- **Ejetar com segurança** uma unidade removível.
- **Montar e desmontar**, inclusive volumes criptografados com LUKS. A senha nunca é gravada em disco.
- **Rede:** computadores encontrados na rede local e atalhos salvos.
- **Conectar a servidor** por SMB, SFTP, NFS, FTP e WebDAV. O programa não grava as senhas.
- **Compartilhar uma pasta** na rede local pelo Samba, com acesso de convidados e permissão por usuário.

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
- **Tamanho da janela.** O programa restaura o tamanho ao abrir. No KDE Plasma, uma regra do KWin pode lembrar a posição.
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

## Requisitos

O pacote para Linux x86-64 requer Wayland e glibc 2.35 ou mais recente.

No Linux, alguns recursos usam programas opcionais: `udisks2` para montar unidades, `avahi` e `smbclient` para a rede, `samba` para compartilhar, `7zip` para compactar e `poppler` para pesquisar em PDF. A [lista completa](docs/MANUAL.pt-BR.md#1-instalar-e-abrir) está no manual.

### X11

No X11, use o [GT Files 0.0.20](https://github.com/germanohs/gtfiles/releases/tag/v0.0.20).

## Compilar a partir do código-fonte

No Linux, instale Rust estável, Clang e LLD. Os comandos abaixo preservam o número da versão.

Abra um terminal na raiz do [código-fonte da 2.0.1](https://github.com/germanohs/gtfiles/releases/download/v2.0.1/GTFiles-2.0.1-source.zip) extraído.

```bash
cargo test --locked
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

A compilação local usa as instruções da CPU deste computador. Para gerar o pacote de distribuição para Linux x86-64 genérico, use o [script de compilação](scripts/release/build.sh).

```bash
bash scripts/release/build.sh
```

## Licença

[MIT](LICENSE) · [Rune · MIT](https://github.com/anomalyco/rune/blob/592a9dfbd56a684ea8912e29e75b09eeeff8ecc9/LICENSE) · [IBM Plex Sans · OFL 1.1](vendor/kit-rune/assets/fonts/IBMPlexSans-LICENSE.txt) · [Inter · OFL 1.1](https://github.com/anomalyco/rune/blob/592a9dfbd56a684ea8912e29e75b09eeeff8ecc9/crates/rune-text-fonts/assets/Inter-LICENSE.txt) · [Phosphor Icons · MIT](vendor/kit-rune/assets/Phosphor-LICENSE.txt)
