# Manual do GT Files

[English](MANUAL.md) | **Português**

Este manual cobre o **GT Files 0.0.15** no Windows e no Linux (Wayland e X11). Para Apple Silicon e Intel, consulte o [guia do macOS](https://github.com/germanohs/gtfiles/blob/v0.0.15/docs/macOS.md).

## Sumário

1. [Instalar e abrir](#1-instalar-e-abrir)
2. [A janela](#2-a-janela)
3. [Navegar entre pastas](#3-navegar-entre-pastas)
4. [Selecionar itens](#4-selecionar-itens)
5. [Copiar, mover e colar](#5-copiar-mover-e-colar)
6. [Criar, renomear e excluir](#6-criar-renomear-e-excluir)
7. [Desfazer](#7-desfazer)
8. [Buscar e pesquisar](#8-buscar-e-pesquisar)
9. [Operações e desempenho](#9-operações-e-desempenho)
10. [Unidades, rede e compartilhamento](#10-unidades-rede-e-compartilhamento)
11. [Compactar e extrair (7-Zip)](#11-compactar-e-extrair-7-zip)
12. [Propriedades](#12-propriedades)
13. [Terminal e comandos do cargo](#13-terminal-e-comandos-do-cargo)
14. [Configurações](#14-configurações)
15. [Atalhos de teclado](#15-atalhos-de-teclado)
16. [Arquivos do programa](#16-arquivos-do-programa)
17. [Limites conhecidos](#17-limites-conhecidos)

## 1. Instalar e abrir

Baixe o [pacote da versão 0.0.15](https://github.com/germanohs/gtfiles/releases/tag/v0.0.15) e extraia os arquivos. No Windows, abra `GTFiles.exe`. No Linux, execute `./GTFiles` dentro da pasta extraída. Para abrir uma pasta específica, use `./GTFiles ~/Documentos`.

Para compilar o código-fonte no Linux, instale Rust estável, Clang, LLD e as bibliotecas de desenvolvimento OpenGL. Na raiz do código-fonte, execute os comandos abaixo.

```bash
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

No Linux, na primeira execução o programa registra o próprio ícone e um atalho no menu de aplicativos. Para instalar todos os tamanhos do ícone manualmente:

```bash
./assets/install-desktop-icon.sh ./target/release/GTFiles
```

Programas opcionais, usados só pelos recursos indicados:

| Recurso | Pacote |
|---|---|
| Montar unidades USB, discos e volumes LUKS | `udisks2`, `util-linux`, um agente Polkit |
| Encontrar computadores e pastas na rede | `avahi`, `smbclient` |
| Conectar a SMB, SFTP, NFS, FTP e WebDAV | `kio-fuse` (KDE) ou `gvfs` (GNOME), `cifs-utils`, `sshfs` |
| Compartilhar uma pasta na rede | `samba` |
| Compactar e extrair | `7zip` ou `p7zip` |
| Pesquisar dentro de PDF | `poppler` (`pdftotext`) |
| Escolher pasta ou arquivo em um diálogo do sistema | `kdialog` ou `zenity` |

Copiar e colar arquivos entre o GT Files e outros gerenciadores (Dolphin, Nautilus, Thunar) funciona sem instalar nada no Wayland. No X11, instale o `xclip`.

## 2. A janela

À esquerda fica a navegação do aplicativo, com cinco páginas:

- **Explorador**: as pastas e os arquivos.
- **Pesquisa**: a pesquisa avançada por nome, conteúdo e datas.
- **Operações**: o andamento das cópias, movimentações, exclusões e compactações.
- **Configurações** e **Sobre**, no rodapé.

A navegação se adapta à largura da janela: aberta com rótulos em janelas largas, só ícones em janelas médias e escondida atrás do botão de menu em janelas estreitas.

A página Explorador tem estas partes:

- **Abas**, no topo. Cada aba é uma pasta. As abas abertas são lembradas ao fechar o programa.
- **Barra de endereço**, com o caminho em partes clicáveis. O botão direito sobre ela oferece **Copiar caminho** e **Editar endereço**.
- **Caixa de busca**, à direita do endereço.
- **Barra de comandos**: Nova pasta, Recortar, Copiar, Colar, Renomear, Excluir, Compactar e Propriedades. À direita ficam Pesquisa avançada, Pesquisar também nas subpastas, Mostrar ocultos, Detalhes, Operações em andamento e Preferências.
- **Painel esquerdo**, com quatro grupos: **Árvore de pastas** (Início e Sistema de arquivos), **Favoritos**, **Este computador** (discos e partições) e **Rede**. A seta de cada grupo expande ou recolhe.
- **Lista de arquivos**, com as colunas Nome, Modificado em, Tipo e Tamanho. Clique no título de uma coluna para ordenar por ela; clique de novo para inverter. As pastas ficam sempre antes dos arquivos.
- **Painel de detalhes**, à direita, com as informações do item selecionado e uma prévia de arquivos de texto. Ele aparece em janelas largas.
- **Barra de status**, embaixo, com a quantidade de pastas e arquivos, o tamanho total, a seleção, o tempo de leitura da pasta e o número de threads em uso.

## 3. Navegar entre pastas

- **Abrir** uma pasta ou um arquivo: clique duas vezes ou pressione `Enter`.
- **Voltar** e **avançar**: `Alt+←` e `Alt+→`, os botões da barra ou os botões laterais do mouse.
- **Pasta acima**: `Alt+↑` ou `Backspace`.
- **Atualizar**: `F5`. A seleção é mantida.
- **Digitar um endereço**: clique no nome da pasta atual ou no espaço livre da barra, ou pressione `Ctrl+L`. O caminho inteiro fica selecionado. Além de caminhos locais, o campo aceita `smb://servidor/pasta`, `\\servidor\pasta`, `sftp://`, `nfs://`, `ftp://` e `dav://`.
- **Ir até um item pelo nome**: com a lista em foco, digite o começo do nome. Repetir a mesma letra percorre os itens que começam com ela.
- **Abas**: `Ctrl+T` abre uma aba na pasta atual, `Ctrl+W` fecha a aba e `Ctrl+Tab` troca de aba. No menu de contexto de uma pasta há **Abrir em nova aba**.
- **Favoritos**: o botão `+` do grupo Favoritos fixa a pasta atual. No menu de contexto de uma pasta, use **Favoritar pasta** ou **Remover dos favoritos**.
- **Mostrar a pasta atual na árvore**: o botão do grupo Árvore de pastas.
- **Arquivos ocultos**: `Ctrl+H` mostra ou esconde.

Se uma pasta deixou de existir (foi apagada ou a unidade foi removida), o programa avisa e continua onde estava.

## 4. Selecionar itens

| Ação | Como fazer |
|---|---|
| Selecionar um item | clique |
| Acrescentar ou tirar um item da seleção | `Ctrl` + clique |
| Selecionar um intervalo | `Shift` + clique, ou `Shift` + setas |
| Selecionar tudo | `Ctrl+A` |
| Mover a seleção | setas, `Page Up`, `Page Down`, `Home`, `End` |
| Limpar a seleção | `Esc` |

## 5. Copiar, mover e colar

**Pela área de transferência.** `Ctrl+C` copia, `Ctrl+X` recorta e `Ctrl+V` cola na pasta atual. No menu de contexto de uma pasta, **Colar dentro desta pasta** cola dentro dela sem precisar abri-la. Com uma pasta do painel esquerdo em foco, os mesmos atalhos agem sobre ela.

A área de transferência é a do sistema: o que for copiado no Dolphin, no Nautilus ou no Thunar pode ser colado no GT Files, e o contrário também.

**Escolhendo o destino.** No menu de contexto, **Copiar para…** e **Mover para…** abrem um seletor de pasta.

**Enviar para outro aplicativo.** Selecione os arquivos e arraste pelo nome ou ícone para fora da janela. Na pesquisa, arraste pelo caminho do arquivo. O GT Files passa o gesto ao sistema ao cruzar a borda da janela. No Linux, o destino pode receber a seleção como cópia via Wayland ou X11. No Windows, o destino negocia a ação com o sistema. Use `Ctrl+Shift+C` para copiar apenas os caminhos como texto.

**Arrastando.** Arraste os itens selecionados para uma pasta da lista, do painel esquerdo ou da barra de endereço. Dentro do mesmo disco o arrasto move; entre discos diferentes ele copia. `Ctrl` força copiar, `Shift` força mover e `Esc` cancela. Arquivos arrastados de outro programa para a janela são copiados para a pasta atual.

**Quando já existe um item com o mesmo nome.** O programa pergunta antes de começar:

- **Substituir** mescla as pastas e troca os arquivos de mesmo nome. O que mais existir no destino é mantido.
- **Copiar com outro nome** (ou **Manter os dois**, ao mover) grava o item com um sufixo no nome.
- **Cancelar** não faz nada.

**Como a cópia é feita.** Toda cópia tem duas etapas: primeiro o inventário completo da origem, depois a execução em paralelo. Em discos Btrfs, XFS e bcachefs o programa usa clonagem de blocos (reflink), que copia sem duplicar os dados. São preservados datas, permissões, atributos estendidos de usuário e arquivos esparsos. Um arquivo só aparece no destino quando está completo.

**Ao mover entre discos**, a origem só é apagada depois que tudo foi copiado sem erro.

**Como administrador.** No Linux, o Polkit pede autorização para copiar, mover, colar ou excluir em pastas protegidas. No Windows, o controle de conta de usuário (UAC) permite autorizar cópias e exclusões.

## 6. Criar, renomear e excluir

- **Nova pasta**: `Ctrl+Shift+N` ou o botão da barra de comandos.
- **Novo arquivo vazio**: botão direito em uma área vazia da lista.
- **Renomear**: `F2`. O item renomeado continua selecionado.
- **Excluir**: `Delete`.

A exclusão é **permanente**: os itens não vão para a lixeira e não podem ser recuperados. O programa sempre pede confirmação antes. Arquivos somente leitura, links simbólicos e arquivos alterados depois do inventário são preservados e aparecem na lista de ocorrências da operação.

## 7. Desfazer

`Ctrl+Z` desfaz a última ação entre estas:

- renomear;
- criar pasta ou arquivo;
- mover (os itens voltam para a pasta de origem);
- copiar (as cópias criadas são excluídas, com confirmação).

O desfazer age só sobre os itens da própria operação. Exclusões não podem ser desfeitas.

## 8. Buscar e pesquisar

**Busca rápida.** `Ctrl+F` leva à caixa de busca. Ela filtra a pasta atual pelo nome enquanto você digita. Com **Pesquisar também nas subpastas** ligado, a busca varre as subpastas em paralelo. `Esc` cancela uma busca em andamento.

**Pesquisa avançada.** `Ctrl+Shift+F` ou a página Pesquisa. Pressione `Enter` em qualquer campo dos critérios para pesquisar.

- **Nome**, em três modos: curingas (`*.rs; *.toml`, com `;` ou `,` separando alternativas), booleano (`relatorio AND 2025`, com `AND`, `OR`, `NOT`, frases entre aspas e parênteses) ou expressão regular.
- **Conteúdo**, em três modos: texto literal, booleano ou expressão regular. A expressão regular tem tempo de execução linear e não trava com padrões maliciosos.
- **Codificação** do texto: Auto (UTF-8 → ISO-8859-1), o padrão, que lê cada arquivo como UTF-8 e, se não for UTF-8 válido, como Latin-1 (lido como Windows-1252); ou automática, UTF-8, ISO-8859-1, Windows-1252 ou IBM850 (DOS).
- **Opções**: Subpastas, Diferenciar maiúsculas, Palavra inteira, Ocultos e DOCX/XLSX/PPTX/PDF (procura também dentro desses documentos).
- **Datas e threads**: intervalos de data de modificação, criação e acesso, e o número de threads de leitura.

Arquivos binários (imagens, vídeos, executáveis) são reconhecidos e ignorados na pesquisa por conteúdo.

Nos resultados, o menu de contexto de cada linha abre o arquivo, abre a pasta dele já com o arquivo selecionado ou copia o caminho. **Exportar com linhas…** grava os resultados com as linhas encontradas e **Exportar caminhos…** grava só a lista de arquivos. Uma pesquisa guarda no máximo 1.000.000 de resultados; acima disso o programa avisa que o resultado é parcial.

**Salvar a lista de uma pasta.** No menu de contexto, **Salvar lista de pastas e arquivos…** grava em um arquivo de texto tudo o que existe na pasta e nas subpastas.

### Índice local opcional no Linux

Em **Pesquisa avançada**, marque **Índice local (texto literal)** para repetir pesquisas em uma árvore de código. A primeira pesquisa constrói o índice e pode demorar mais. Cada nova busca confere os metadados e relê os candidatos. Para fontes ABL antigos, mantenha a opção de UTF-8 com fallback para Windows-1252.

O índice usa trigramas para termos ASCII com três ou mais bytes. Arquivos acima de 1 MiB, documentos e codificações incompatíveis seguem pelo leitor habitual. O limite por raiz é de 150 mil registros. A identificação por dispositivo, inode, tamanho e data de alteração do inode depende da precisão do sistema de arquivos. Prefira a varredura direta em sistemas remotos ou com horários de baixa resolução.

Os bitmaps podem revelar fragmentos do conteúdo. Ficam no diretório privado `$XDG_CACHE_HOME/gtfiles-trigrams-v1` ou `~/.cache/gtfiles-trigrams-v1`. Para descartar o índice, feche o programa e remova apenas esse diretório de cache. Desmarcar a opção faz a busca direta sem apagar o índice.

## 9. Operações e desempenho

A página **Operações** mostra cada operação em andamento ou concluída, com o percentual, os arquivos e bytes já processados, a velocidade, os arquivos por segundo, o tempo restante estimado e as threads em uso. Várias operações podem rodar ao mesmo tempo, e cada uma pode ser cancelada. Se houver ocorrências (arquivos que não puderam ser copiados ou excluídos), **Ver detalhes…** lista cada uma.

Em **Configurações → Desempenho (threads de E/S)** ficam quatro ajustes, cada um de 1 a 64:

| Ajuste | O que faz | Padrão |
|---|---|---|
| Cópia: scanners | threads que fazem o inventário da origem | 32 |
| Cópia: workers | arquivos copiados ao mesmo tempo | 8 |
| Exclusão: scanners | threads que fazem o inventário | 32 |
| Exclusão: workers | arquivos excluídos ao mesmo tempo | 8 |

Há três perfis prontos:

- **Padrão**: 32 scanners e 8 workers.
- **HD/USB**: poucas threads, para discos mecânicos e pendrives, onde muita concorrência atrapalha.
- **NVMe máximo**: scanners e workers no limite do processador.

Os valores configurados são limites. Novos trabalhos dividem os recursos com operações já em curso. No Btrfs, a cópia usa até quatro workers no mesmo volume ou oito entre volumes. A exclusão usa até dois.

Em processadores híbridos que o Linux identifica por `cpu_core`, a partir de 4.096 arquivos no mesmo volume Btrfs, o GT Files tenta usar os núcleos de desempenho para os trabalhadores da cópia em paralelo. A varredura e as outras operações continuam com a afinidade normal. Se o sistema não expõe a topologia ou restringe os núcleos disponíveis, a cópia continua com a afinidade permitida. Para comparar o comportamento sem essa preferência, inicie com `GT_DISABLE_COPY_AFFINITY=1 ./GTFiles`.

O arquivo [benchmark/README.pt-BR.md](benchmark/README.pt-BR.md) traz testes medidos de cópia e de exclusão, comparados com o Dolphin, o Nautilus, o `cp`, o `rsync` e o `rm`.

## 10. Unidades, rede e compartilhamento

**Este computador.** O grupo lista os discos, as partições e as unidades USB, montados ou não. Clique em uma unidade desmontada para montar. O menu de contexto oferece **Abrir**, **Abrir em nova aba**, **Desmontar**, **Ejetar com segurança** e **Propriedades**. Volumes criptografados (LUKS) pedem a senha, que vai direto para o `udisks` e nunca é gravada em disco. O botão do grupo atualiza a lista.

**Rede.** O grupo mostra os computadores encontrados na rede local e os atalhos salvos. **Conectar a servidor…** abre o formulário de conexão para SMB, SFTP, NFS, FTP e WebDAV, com servidor, pasta, usuário, domínio e porta. Os atalhos de rede são lembrados, mas as senhas não são gravadas.

**Compartilhar uma pasta.** Em **Propriedades** de uma pasta, a aba **Compartilhar** publica a pasta na rede local pelo Samba: nome do compartilhamento, acesso de convidados e permissão por usuário. **Mostrar o status do Samba** confere se o serviço está instalado e em execução, e **Ver endereços** mostra por quais endereços os outros computadores alcançam a pasta.

## 11. Compactar e extrair (7-Zip)

No menu de contexto de um arquivo compactado: **Extrair aqui** e **Extrair para pasta com o nome do arquivo**.

**Compactar…** abre um diálogo com o nome do arquivo, o formato (7z, zip, tar, gz ou xz), o nível (de Armazenar a Ultra), senha opcional e a opção de criptografar também os nomes dos arquivos. O 7-Zip usa todos os núcleos.

## 12. Propriedades

`Alt+Enter` ou **Propriedades** no menu de contexto.

- **Arquivo ou pasta**: local, tamanho, espaço ocupado em disco, datas de criação, modificação e acesso, permissões e dono. Para pastas, o tamanho e a contagem de arquivos e pastas são calculados em paralelo, e o cálculo pode ser interrompido. Links simbólicos não são seguidos e são contados à parte.
- **Vários itens**: os totais da seleção.
- **Unidade**: capacidade, espaço usado e livre, sistema de arquivos, dispositivo e criptografia.

## 13. Terminal e comandos do cargo

`Shift+F4` abre o terminal na pasta atual. No menu de contexto de uma pasta há **Abrir no terminal** e, em pastas com `Cargo.toml`, os comandos `cargo build`, `cargo build --release`, `cargo clean`, `cargo clean` seguido de `build --release`, `cargo run`, `cargo run --release`, `cargo check`, `cargo test`, `cargo clippy` e `cargo update`, que rodam no terminal com a saída ao vivo. Em **Configurações → Menu das pastas: terminal** você escolhe quais itens aparecem.

## 14. Configurações

Todas as opções valem na hora, sem botão Salvar.

| Grupo | Opções |
|---|---|
| Aparência | tema claro, escuro ou o do sistema; idioma (português, inglês ou o do sistema); altura das linhas da lista |
| Painel de detalhes | mostrar ou esconder o painel à direita |
| Colunas da lista de arquivos | mostrar ou esconder Modificado em, Tipo e Tamanho |
| Janela | lembrar posição e tamanho; abrir via X11/XWayland |
| Desempenho (threads de E/S) | scanners e workers de cópia e de exclusão; perfis prontos; intervalo de atualização do progresso |
| Pesquisa | buscar também nas subpastas |
| Painel esquerdo ao abrir o app | quais grupos começam abertos |
| Menu das pastas: terminal | quais comandos aparecem no menu de contexto |
| Arquivo de configuração | onde as preferências são gravadas |

Sobre a posição da janela: no Wayland os aplicativos não podem escolher a própria posição. O tamanho é guardado pelo programa. Para a posição, no KDE Plasma o botão **Criar regra** cria uma regra de janela do KWin. A alternativa é **Abrir via X11/XWayland**, que lembra a posição mas deixa o texto menos nítido em escala fracionária.

## 15. Atalhos de teclado

| Atalho | Ação |
|---|---|
| `Enter` | abrir o item selecionado |
| `Backspace`, `Alt+↑` | pasta acima |
| `Alt+←`, `Alt+→` | voltar e avançar |
| `F5` | atualizar |
| `Ctrl+L` | editar o endereço |
| `Ctrl+F` | busca rápida |
| `Ctrl+Shift+F` | pesquisa avançada |
| `Ctrl+T`, `Ctrl+W` | nova aba, fechar aba |
| `Ctrl+Tab`, `Ctrl+Shift+Tab` | próxima aba, aba anterior |
| `Ctrl+Shift+C` | copiar caminhos como texto |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V` | copiar, recortar, colar |
| `Ctrl+Z` | desfazer |
| `Ctrl+A` | selecionar tudo |
| `Ctrl+Shift+N` | nova pasta |
| `F2` | renomear |
| `Delete` | excluir (permanente, com confirmação) |
| `Alt+Enter` | propriedades |
| `Ctrl+H` | mostrar ou esconder arquivos ocultos |
| `Shift+F4` | abrir o terminal na pasta atual |
| `Ctrl+,` | configurações |
| `Esc` | cancelar o arrasto, a busca ou a seleção |

Os atalhos do explorador só agem quando a página Explorador está na tela e nenhum diálogo está aberto.

## 16. Arquivos do programa

- **Preferências**: `GTFiles.conf`, na mesma pasta do executável. Em **Configurações → Arquivo de configuração** dá para escolher a pasta corrente ou uma pasta informada. Se a pasta do executável não aceitar gravação, é usado `~/.config/gt-files/settings.json`. A variável de ambiente `GT_CONFIG` aponta para outro arquivo.
- **Registro de erros inesperados**: `~/.local/state/gt-files/last-error.log`.
- **Atalho do menu**: `~/.local/share/applications/br.gt.Files.desktop`.

Atenção: `cargo clean` apaga a pasta `target/` e, com ela, o `GTFiles.conf` que estiver ao lado do executável.

## 17. Limites conhecidos

- A exclusão é sempre permanente. Não há lixeira.
- A interface existe só em português e inglês. As datas aparecem sempre como dia/mês/ano.
- Arquivos arrastados de outro programa caem sempre na pasta atual, mesmo quando soltos sobre uma subpasta.
- A opção **Subpastas** da pesquisa avançada e o botão **Pesquisar também nas subpastas** da busca rápida são a mesma preferência.
- No Wayland, lembrar a posição da janela depende de uma regra do KDE ou de abrir via X11.
- No Windows não há a aba Compartilhar (compartilhamento Samba), e os programas opcionais que só existem no Linux não são usados.
