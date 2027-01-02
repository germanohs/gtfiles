<p align="center"><img src="assets/icons/br.gt.Files-128.png" width="88" alt="GT Files"></p>

<h1 align="center">GT Files</h1>

<p align="center"><strong>Gerenciador de arquivos em Rust para Linux</strong></p>

[English](README.md) · **Português** · [v2.0.13](https://github.com/germanohs/gtfiles/releases/tag/v2.0.13) · [Manual](docs/MANUAL.pt-BR.md) · [Desempenho](docs/benchmark/README.pt-BR.md) · [Guia para agentes](AGENTS.md) · [MIT](LICENSE)

O GT Files roda no **Linux (Wayland)**. Navegue por pastas em abas, copie e exclua arquivos em paralelo e pesquise no conteúdo de milhares de arquivos.

**Baixar GT Files 2.0.13** · [Linux x64](https://github.com/germanohs/gtfiles/releases/download/v2.0.13/GTFiles-2.0.13-linux-x86_64.tar.gz)

**Novidades da 2.0.13** · Busca direta no conteúdo e melhorias na cópia de links simbólicos e arquivos esparsos.

![GT Files em português, com três abas abertas e o painel de detalhes](docs/images/01_explorador_escuro.pt-BR.png)

**Nesta página** · [Baixar](#baixar-2013) · [Novidades](#novidades-da-2013) · [Desempenho](#desempenho) · [Funções](#funções) · [Atalhos](#atalhos-de-teclado) · [Requisitos](#requisitos) · [Compilar](#compilar-a-partir-do-código-fonte)

## Baixar 2.0.13

Para conferir o download, coloque o arquivo `SHA256SUMS` na mesma pasta do pacote e execute `sha256sum --check --ignore-missing SHA256SUMS`. Em seguida, extraia o pacote em uma pasta nova.

| Plataforma | Download | Depois de extrair |
|---|---|---|
| Linux x64 · Wayland · glibc 2.35+ | [GTFiles · tar.gz](https://github.com/germanohs/gtfiles/releases/download/v2.0.13/GTFiles-2.0.13-linux-x86_64.tar.gz) | Execute `./GTFiles` |

[SHA-256](https://github.com/germanohs/gtfiles/releases/download/v2.0.13/SHA256SUMS) · [Notas da versão](https://github.com/germanohs/gtfiles/releases/tag/v2.0.13) · [Código-fonte · ZIP](https://github.com/germanohs/gtfiles/releases/download/v2.0.13/GTFiles-2.0.13-source.zip)

O pacote Linux inclui os manuais em português e inglês.

## Novidades da 2.0.13

- **Busca direta no conteúdo.** A pesquisa avançada lê os arquivos diretamente. O índice local opcional foi removido. A busca por texto ou expressão regular continua disponível, inclusive em documentos compatíveis.
- **Cópia de arquivos.** Links simbólicos são recriados sem seguir o alvo. Arquivos esparsos mantêm as lacunas nos sistemas de arquivos compatíveis. A cópia acusa erro quando a origem contém mais dados do que o tamanho informado.
- **Guias técnicos.** Veja as [instruções para agentes](AGENTS.md), os [limites conhecidos](docs/agentes/LIMITES.md) e o [guia do usuário e do desenvolvedor](docs/GTFiles-Guia-Usuario-Desenvolvedor.pt-BR.docx).

### Novidades da 2.0.12

- **Pasta do histórico.** Escolha o local em **Configurações → Histórico de operações**. O padrão é a subpasta privada `Historico` ao lado do executável. Um destino novo recebe uma cópia do histórico atual. Se já existir um banco desse perfil no destino, o GT Files abre esse banco sem mesclar registros. O banco anterior permanece na origem.
- **Prazo de retenção.** O padrão, `0`, mantém todos os registros. Um valor positivo remove os registros vencidos do banco ativo ao aplicar, ao abrir o programa e a cada hora. A limpeza continua com a gravação pausada e preserva seus arquivos.

### Novidades da 2.0.11

- **Menu do KDE.** O instalador manual e o aplicativo usam o mesmo atalho, com a categoria Sistema e palavras de busca em português e inglês. O atalho mantém o suporte à abertura de pastas e a caminhos com espaços e caracteres especiais.
- **Instalação.** O instalador verifica se o executável existe antes de atualizar o menu e grava o atalho de forma atômica.

### Novidades da 2.0.10

- **Barra personalizável.** Clique com o botão direito na barra ou abra **Configurações → Barra de comandos**. Escolha entre 20 funções e use **Ordenar botões** para mudar a sequência. Os 14 comandos padrão incluem **Permissões**, **Extrair para pasta** e **Copiar caminho** com nome e extensão (`Ctrl+Shift+C`).
- **Histórico local ativado por padrão.** Use `Ctrl+Shift+H` para pesquisar por nome, origem, destino, erro, tipo de operação, resultado, data ou tamanho. O histórico guarda caminhos e mensagens de erro no perfil local. Em **Operações → Histórico**, você pode pausar a gravação ou remover registros sem alterar os arquivos.
- **Operações em paralelo.** O motor agrupa arquivos pequenos por pasta e distribui a exclusão em lotes. A gravação e a consulta do histórico usam threads separadas.
- **Proteção dos arquivos.** A cópia verifica mudanças na origem e no destino durante a transferência. Desfazer uma cópia ou duplicação pede confirmação e verifica alterações antes de excluir os itens.

### Para quem vem da 0.0.20

- **Interface nova.** As janelas, os menus e os diálogos foram refeitos com o [Rune](https://github.com/anomalyco/rune). As Configurações continuam com os temas claro e escuro, a cor de destaque e o idioma, e o seu arquivo de preferências continua valendo.
- **Colunas.** Arraste um título para mudar a coluna de lugar e uma divisória para mudar a largura, na lista de arquivos e nos resultados da pesquisa. Pelo teclado, chegue aos títulos com `Tab`, escolha um com as setas, ordene com `Enter` e veja as outras opções com `Shift+F10`.
- **Ordenação.** No primeiro clique, a lista mostra os arquivos maiores primeiro, as datas mais recentes primeiro ou os nomes de A a Z.
- **Resultados da pesquisa.** O local começa na pasta pesquisada, e os arquivos de mesmo nome ficam sempre na mesma ordem.
- **CPU e memória.** Ao abrir uma pasta com 100 mil arquivos no Linux, o GT Files 2.0.0 usou 600 ms de CPU nos três primeiros segundos, ante 350 ms na 0.0.20. A memória residente passou de 185 para 253 MiB. [Detalhes do teste](docs/benchmark/README.pt-BR.md#abertura-no-wayland)

## Desempenho

### Linux e RTX 4070

O GT Files pode exibir a janela pela CPU enquanto o Vulkan inicia. Esta revisão dá preferência à GeForce RTX 4070 para desenhar a interface, incluindo a edição Laptop. O Rune escolhe outro adaptador automaticamente se a placa não estiver disponível ou não for compatível com o compositor Wayland. As operações de arquivos continuam na CPU.

Para verificar qual placa desenha a janela, execute `RUNE_GPU_LOG=1 ./GTFiles` a partir da pasta do executável. Procure por `a surface draws with wgpu Vulkan` seguido do nome da placa. Para testar o desenho pela CPU, use `RUNE_CPU_FIRST=only ./GTFiles`.

Em uma máquina com Vulkan confirmado, `RUNE_CPU_FIRST=off ./GTFiles` abre a janela diretamente na GPU e evita alocar os primeiros quadros na CPU. A janela pode demorar mais a aparecer com o cache de shaders vazio. Se a GPU falhar ao iniciar, abra novamente com `./GTFiles` para recuperar a inicialização automática.

No Linux com glibc, o Rune pode devolver ao sistema páginas livres das bibliotecas C depois de compilar shaders e quando a janela fica ociosa. Para comparar o consumo sem essa limpeza, use `RUNE_MALLOC_TRIM=0 ./GTFiles`. O jemalloc continua gerenciando as alocações do Rust.

[Testes de navegação, pesquisa e transferência no Linux](docs/benchmark/README.pt-BR.md)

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
- **Metadados.** O programa preserva datas, permissões, atributos estendidos de usuário e arquivos esparsos nos sistemas de arquivos compatíveis. Links simbólicos são copiados como links, sem serem seguidos.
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
| `Ctrl+Shift+PageUp`, `Ctrl+Shift+PageDown` | mover a aba ativa para a esquerda ou para a direita |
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

Abra um terminal na raiz do [código-fonte da 2.0.13](https://github.com/germanohs/gtfiles/releases/download/v2.0.13/GTFiles-2.0.13-source.zip) extraído.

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
