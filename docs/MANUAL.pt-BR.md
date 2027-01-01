# Manual do GT Files

[English](MANUAL.md) | **Português**

Este manual descreve o **GT Files 2.0.12** no Linux com Wayland.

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

Baixe o [pacote da versão 2.0.12](https://github.com/germanohs/gtfiles/releases/download/v2.0.12/GTFiles-2.0.12-linux-x86_64.tar.gz) e extraia os arquivos. Execute `./GTFiles` dentro da pasta extraída. Para abrir uma pasta específica, use `./GTFiles ~/Documentos`.

Na primeira abertura, o GT Files registra o atalho na categoria Sistema. Para atualizar o menu sem abrir o programa, execute `bash assets/install-desktop-icon.sh` dentro da pasta extraída. Para instalar pelo código-fonte, execute `bash assets/install-desktop-icon.sh "/caminho/para/GTFiles"` na raiz do projeto. Use o caminho da instalação principal para manter o menu apontando para ela.

Para compilar o código-fonte no Linux, instale Rust estável, Clang e LLD. Na raiz do código-fonte, execute os comandos abaixo.

```bash
GT_NO_BUMP=1 cargo build --release --locked
./target/release/GTFiles
```

Para testar uma compilação local sem alterar o atalho da instalação principal, use `GT_NO_BUMP=1 GT_NO_DESKTOP_INTEGRATION=1 cargo build --release --locked` no código em desenvolvimento.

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

Copiar e colar arquivos entre o GT Files e outros gerenciadores (Dolphin, Nautilus, Thunar) funciona sem instalar nada.

## 2. A janela

À esquerda fica a navegação do aplicativo, com cinco páginas.

- **Explorador**: as pastas e os arquivos.
- **Pesquisa**: a pesquisa avançada por nome, conteúdo e datas.
- **Operações**: o andamento das cópias, movimentações, exclusões e compactações.
- **Configurações** e **Sobre**, no rodapé.

Em janelas largas, o botão de menu alterna entre os rótulos e só os ícones. Em janelas médias e estreitas ficam só os ícones.

A página Explorador tem estas partes:

- **Abas**, no topo. Cada aba é uma pasta. As abas abertas são lembradas ao fechar o programa.
- **Barra de endereço**, com o caminho em partes clicáveis. O botão direito sobre ela oferece **Copiar caminho** e **Editar endereço**.
- **Caixa de busca**, à direita do endereço. Ao lado dela ficam os controles para incluir subpastas e abrir a pesquisa avançada.
- **Barra de comandos**. Clique com o botão direito numa área livre da barra ou abra **Configurações → Barra de comandos**. Marque os botões desejados entre os 20 disponíveis. As mudanças são salvas no perfil e valem imediatamente. Quem ainda não personalizou a barra recebe 14 comandos. **Ordenar botões** mostra os comandos visíveis da esquerda para a direita. Use as setas para avançar ou recuar uma posição e as setas com traço para ir ao início ou ao fim. **Escolher botões** volta à seleção. **Restaurar ordem** mantém os botões escolhidos. **Restaurar padrão** repõe a seleção e a ordem originais da barra. É possível desmarcar todos e voltar pelas Configurações. Esconder um botão mantém seu atalho de teclado. Em janelas estreitas, passe o ponteiro sobre um ícone para ler a ação.
  - **Permissões** abre a aba de permissões dos itens selecionados ou, sem seleção, da pasta atual.
  - **Extrair para pasta** usa o 7-Zip com um arquivo compactado selecionado. Por exemplo, `Projeto.v2.zip` vai para `Projeto.v2/`. O GT Files também reconhece extensões compostas como `.tar.gz` ao formar o nome da pasta.
  - **Copiar caminho** (`Ctrl+Shift+C`) copia como texto o caminho completo, com o nome e a extensão. Com vários itens, cada caminho ocupa uma linha na ordem da lista.
- **Painel esquerdo**, com quatro grupos: **Árvore de pastas** (Início e Sistema de arquivos), **Favoritos**, **Este computador** (discos e partições) e **Rede**. A seta de cada grupo expande ou recolhe.
- **Lista de arquivos**, com as colunas Nome, Modificado em, Tipo e Tamanho. Clique no título de uma coluna para ordenar por ela; clique de novo para inverter. O primeiro clique traz os maiores em Tamanho, os mais recentes em Modificado em e a ordem alfabética em Nome e Tipo. Arraste um título para mudar a coluna de lugar e a divisória entre dois títulos para mudar a largura; dois cliques na divisória voltam às larguras padrão. O botão direito no título faz o mesmo sem arrastar. Pelo teclado, chegue aos títulos com `Tab`, escolha um com as setas, ordene com `Enter` e use a tecla Menu ou `Shift+F10` para mudar o lugar ou a largura. As pastas ficam sempre antes dos arquivos.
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
- **Reorganizar abas** — arraste uma aba para a posição desejada. A marca indica onde ela ficará. Pressione `Esc` para cancelar. As setas ao lado de **+** movem a aba ativa, assim como `Ctrl+Shift+PageUp` (esquerda) e `Ctrl+Shift+PageDown` (direita).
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

**Duplicar na mesma pasta.** Clique com o botão direito sobre um arquivo, uma pasta ou uma seleção e escolha **Duplicar**. A cópia de `relatório.txt` recebe o nome `relatório (2).txt`. Se ele já existir, o GT Files tenta `(3)` e assim por diante. A ação mantém o conteúdo da área de transferência e inclui as subpastas vazias. Na árvore lateral e nos resultados da busca, a cópia fica ao lado do original. No Explorador, use `Ctrl+Z` e confirme para remover as cópias criadas pelo lote.

**Escolhendo o destino.** No menu de contexto, **Copiar para…** e **Mover para…** abrem um seletor de pasta.

**Enviar para outro aplicativo.** Selecione os arquivos e arraste pelo nome ou ícone para fora da janela. Na pesquisa, arraste pela linha do arquivo. O GT Files passa o gesto ao sistema ao cruzar a borda da janela. O destino recebe a seleção como cópia pelo Wayland. Use `Ctrl+Shift+C` para copiar apenas os caminhos como texto.

**Arrastando.** Arraste os itens selecionados para uma pasta da lista, do painel esquerdo ou da barra de endereço. Dentro do mesmo disco o arrasto move; entre discos diferentes ele copia. `Ctrl` força copiar, `Shift` força mover e `Esc` cancela. No Explorador, arquivos arrastados de outro programa são copiados para a pasta atual.

**Quando já existe um item com o mesmo nome.** O programa pergunta antes de começar:

- **Substituir** mescla as pastas e troca os arquivos de mesmo nome. O que mais existir no destino é mantido.
- **Copiar com outro nome** (ou **Manter os dois**, ao mover) grava o item com um sufixo no nome.
- **Cancelar** não faz nada.

**Como a cópia é feita.** Toda cópia tem duas etapas: primeiro o inventário completo da origem, depois a execução em paralelo. Em discos Btrfs, XFS e bcachefs o programa usa clonagem de blocos (reflink), que copia sem duplicar os dados. São preservados datas, permissões, atributos estendidos de usuário e arquivos esparsos. Links simbólicos são recriados como links, com o mesmo destino, sem copiar o item para onde apontam. Um arquivo só aparece no destino quando está completo.

**Ao mover entre discos**, a origem só é apagada depois que tudo foi copiado sem erro.

**Como administrador.** O Polkit pede autorização para copiar, mover, colar ou excluir em pastas protegidas.

## 6. Criar, renomear e excluir

- **Nova pasta**: `Ctrl+Shift+N` ou o botão da barra de comandos.
- **Novo arquivo vazio**: botão direito em uma área vazia da lista.
- **Renomear**: `F2`. O item renomeado continua selecionado.
- **Excluir**: `Delete`.

A exclusão é **permanente**: os itens não vão para a lixeira e não podem ser recuperados. O programa sempre pede confirmação antes. Links simbólicos e arquivos alterados depois do inventário são preservados e aparecem na lista de ocorrências da operação.

## 7. Desfazer

`Ctrl+Z` desfaz a última ação entre estas:

- renomear;
- criar pasta ou arquivo;
- mover (os itens voltam para a pasta de origem);
- copiar (as cópias criadas são excluídas, com confirmação).

Ao desfazer uma cópia ou duplicação, confira os caminhos antes de confirmar. Se o inventário detectar alterações posteriores à cópia, o GT Files preserva o lote e informa o motivo em Operações. Essa verificação depende da precisão do horário de alteração de metadados do sistema de arquivos. Exclusões não podem ser desfeitas. O histórico salvo serve para consulta e o comando Desfazer vale apenas para a sessão atual.

## 8. Buscar e pesquisar

**Busca rápida.** `Ctrl+F` leva à caixa de busca. Ela filtra a pasta atual pelo nome enquanto você digita. Com **Pesquisar também nas subpastas** ligado, a busca varre as subpastas em paralelo. A coluna **Local** identifica a pasta de cada resultado, inclusive em janelas estreitas. `Esc` cancela uma busca em andamento.

**Pesquisa avançada.** `Ctrl+Shift+F` ou a página Pesquisa. Pressione `Enter` em qualquer campo dos critérios para pesquisar.

- **Nome**, em três modos: curingas (`*.rs; *.toml`, com `;` ou `,` separando alternativas), booleano (`relatorio AND 2025`, com os operadores em maiúsculas `AND`, `OR`, `NOT`, frases entre aspas e parênteses) ou expressão regular.
- **Conteúdo**, em três modos: texto literal, booleano ou expressão regular. A expressão regular tem tempo de execução linear e não trava com padrões maliciosos.
- **Codificação** do texto: Auto (UTF-8 → ISO-8859-1), o padrão, que lê cada arquivo como UTF-8 e, se não for UTF-8 válido, como Latin-1 (lido como Windows-1252); ou automática, UTF-8, ISO-8859-1, Windows-1252 ou IBM850 (DOS).
- **Opções**: Subpastas, Diferenciar maiúsculas, Palavra inteira, Ocultos e DOCX/XLSX/PPTX/PDF (procura também dentro desses documentos).
- **Datas e threads**: intervalos de data de modificação, criação e acesso, e o número de threads de leitura.

Arquivos binários (imagens, vídeos, executáveis) são reconhecidos e ignorados na pesquisa por conteúdo.

Os resultados usam as mesmas colunas da lista do Explorador, com **Local** sempre à vista, e as linhas encontradas aparecem embaixo de cada arquivo. Ordenar, mudar de lugar e mudar a largura funcionam do mesmo jeito; a ordem e as larguras valem para as duas listas, e a ordenação é de cada uma. A exportação segue a ordem da tela.

Pesquisas por **Conteúdo** não têm limite fixo de resultados, mesmo com filtros de nome e data. Pesquisas amplas podem usar mais memória. Clique em **Parar** para interromper a busca e manter os resultados já encontrados. Se o campo **Conteúdo** estiver vazio, a pesquisa avançada mantém o limite de 1.000.000 de resultados.

**Sair da pesquisa** ou mudar de página pelo menu lateral libera os resultados e mantém os critérios digitados. **Limpar** também apaga os critérios. Para continuar usando a lista, clique em **Mostrar no Explorador**. Ao trocar de aba, o GT Files descarta as prévias e refaz a busca quando você volta. Uma exportação em andamento mantém os dados necessários até terminar.

O total inclui todas as linhas encontradas. A prévia mostra até 200 linhas por arquivo, com até 512 caracteres por linha.

O menu de contexto de cada resultado permite abrir o arquivo, abrir a pasta com o arquivo selecionado ou copiar o caminho. **Exportar com linhas…** grava os caminhos e as prévias exibidas. **Exportar caminhos…** grava só a lista de arquivos.

**Salvar a lista de uma pasta.** No menu de contexto, **Salvar lista de pastas e arquivos…** grava em um arquivo de texto tudo o que existe na pasta e nas subpastas.

### Índice local opcional no Linux

Por padrão, a pesquisa lê os arquivos diretamente. Quando você ativa o índice, o GT Files grava os dados em arquivos binários próprios.

Em **Pesquisa avançada**, marque **Índice local (texto literal)** para repetir pesquisas em uma árvore de código. A primeira pesquisa constrói o índice e pode demorar mais. Cada nova busca confere os metadados e relê os candidatos. Para fontes ABL antigos, mantenha a opção de UTF-8 com fallback para Windows-1252.

O índice usa trigramas para termos ASCII com três ou mais bytes. Arquivos acima de 1 MiB, documentos e codificações incompatíveis seguem pelo leitor habitual. O limite por raiz é de 150 mil registros. A identificação por dispositivo, inode, tamanho e data de alteração do inode depende da precisão do sistema de arquivos. Prefira a varredura direta em sistemas remotos ou com horários de baixa resolução.

Os bitmaps podem revelar fragmentos do conteúdo. Ficam no diretório privado `$XDG_CACHE_HOME/gtfiles-trigrams-v1` ou `~/.cache/gtfiles-trigrams-v1`. Para descartar o índice, feche o programa e remova apenas esse diretório de cache. Desmarcar a opção faz a busca direta sem apagar o índice.

## 9. Operações e desempenho

Em **Operações → Sessão**, as tarefas em andamento aparecem primeiro, seguidas das que têm erros e das concluídas. O painel mostra percentual, contagens, velocidade e estimativa de tempo. Depois do inventário, **Cópia · 4 de 8 workers** indica que a fila pode copiar até quatro arquivos ao mesmo tempo com um limite configurado de oito. **Ver detalhes…** lista as ocorrências. **Limpar concluídas** remove tarefas da sessão e mantém os registros salvos.

### Consultar o histórico

Abra **Operações → Histórico** ou use `Ctrl+Shift+H`. O botão **Histórico** também pode ser adicionado à barra de comandos. Por padrão, o GT Files grava o resultado quando a operação termina, inclusive se houver erros ou cancelamento. Isso vale para cópia, movimentação, exclusão, duplicação, renomeação, criação de arquivos e pastas, alteração de permissões, compactação e extração. O histórico começa quando você usa uma versão com esse recurso.

- Digite termos separados por espaços, como `relatorio KC3000`. Os termos podem estar em campos diferentes do mesmo registro. A busca ignora maiúsculas e acentos.
- Em **Filtros**, combine operação, resultado, campo pesquisado, tipo de execução (normal, administrador ou desfazer), período de conclusão e tamanho mínimo processado em MiB. As datas incluem os dois dias no horário local. Ordene por data, tamanho, duração ou taxa média.
- Abra a seta de um registro para ver os horários, as métricas disponíveis e os caminhos. `Ctrl+F` busca dentro da operação aberta. **Copiar página** inclui os dados das linhas visíveis na página atual, com até 25 campos. O botão ao lado de cada campo copia só o valor.
- Ficam registrados os itens selecionados, o destino solicitado, os caminhos criados informados pelo motor e até 200 mensagens de erro por operação. Ao copiar uma pasta, o histórico guarda a pasta selecionada. O conteúdo dos arquivos e a lista recursiva de todos os descendentes ficam de fora.
- Desligue **Gravar histórico** para pausar novos registros e continuar consultando os anteriores. A opção também fica em **Configurações → Histórico de operações**. **Remover registro** e **Limpar todo o histórico** pedem confirmação e mantêm os arquivos no disco. A limpeza geral inclui os registros fora do filtro. `F5` atualiza a consulta, inclusive após operações feitas em outra janela.

Uma thread grava o histórico e outra lê as consultas. Nos lotes grandes, várias threads preparam os caminhos para a busca. Só uma página de resultados por vez é enviada à janela.

### Desempenho

Em **Configurações → Desempenho (threads de E/S)** ficam quatro ajustes, cada um de 1 a 64:

| Ajuste | O que faz | Padrão |
|---|---|---|
| Cópia: scanners | threads que fazem o inventário da origem | 32 |
| Cópia: workers | máximo de arquivos copiados ao mesmo tempo | 8 |
| Exclusão: scanners | threads que fazem o inventário | 32 |
| Exclusão: workers | arquivos excluídos ao mesmo tempo | 8 |

Em **Perfis prontos**, o botão destacado indica qual perfil corresponde aos quatro limites atuais. Se você ajustar um valor manualmente e nenhum perfil corresponder, nenhum botão fica destacado.

- **Padrão** usa 32 scanners e 8 workers na cópia e na exclusão.
- **HD/USB** usa 4 scanners, 2 workers de cópia e 4 de exclusão. É uma opção para discos mecânicos e pendrives.
- **Maquina DEV** reduz a concorrência para quem compila enquanto copia ou exclui arquivos.
- **NVMe máximo** ajusta os limites ao número de threads lógicas do processador.

### Maquina DEV

Em janelas largas, a barra de status mostra o perfil correspondente aos quatro limites ou **Personalizado**.

Abra **Configurações → Desempenho → Perfis prontos** e clique em **Maquina DEV**. O GT Files calcula os limites ao clicar. Para a cópia e a exclusão, usa metade das threads lógicas para o inventário e um quarto para a execução, com limites de 8 scanners e 4 workers. Arredonda para uma opção disponível, com o mínimo de 1. Em uma máquina com 8 threads são 4 e 2. Com 16 ou mais, como no Core i9-14900HX, são 8 e 4.

O aplicativo salva os quatro valores para as próximas operações. A pesquisa, o modo de gravação e o intervalo de atualização mantêm os próprios ajustes. O perfil pode reduzir o tempo de CPU e aumentar a duração de uma cópia. Para voltar aos limites originais, clique em **Padrão**.

### Modo de gravação

No Linux, **Modo de gravação** vale para as próximas cópias e para a etapa de cópia ao mover arquivos entre discos.

- **Padrão (cache do sistema)** usa o cache do Linux e pode indicar conclusão enquanto o sistema ainda grava. Ao copiar um arquivo grande de outro volume local para Btrfs, o GT Files pode pedir que o Linux comece a gravar durante a leitura, sem esperar pela sincronização final.
- **Gravação contínua** inicia a gravação durante a leitura e espera pela sincronização dos dados antes de publicar cada arquivo elegível. Isso pode reduzir o tempo até os dados chegarem ao disco e aumentar o tempo exibido na janela. Se a sincronização falhar, o GT Files conserva a origem e o arquivo que seria substituído.

O modo contínuo atua a partir de **32 MiB por arquivo** quando ambos os volumes usam Btrfs, ext4, XFS ou F2FS. Arquivos menores, cópias por clonagem de blocos, renomeações, pastas de rede e operações com elevação de privilégios seguem o caminho habitual. **Finalizando a gravação…** indica que o último bloco foi entregue e ainda há arquivos a sincronizar ou publicar. Consulte os [testes com dois SSDs](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/io-2026-12-19.md).

Os valores configurados são limites. Novos trabalhos dividem os recursos com operações já em curso. No Btrfs, a cópia usa até quatro executores no mesmo volume ou oito entre volumes. Muitos arquivos pequenos de outro volume local podem usar até cinco. A exclusão usa até dois.

Ao copiar um único arquivo de outro volume local para Btrfs com pelo menos duas vagas disponíveis, o GT Files pode ler e gravar simultaneamente. A partir de 256 MiB contíguos, usa dois blocos de 2 MiB e dá preferência aos núcleos de desempenho durante essa etapa. A partir de 1 GiB contíguo, o modo padrão pode antecipar a gravação se o primeiro bloco exigiu acesso ao disco. Veja as [medições com arquivos grandes](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/arquivos-grandes-btrfs-2026-12-20.md).

Ao copiar **dois arquivos de pelo menos 256 MiB cada** para Btrfs a partir de outro volume local, o GT Files pode usar um leitor auxiliar por arquivo se houver quatro vagas. Para **três ou mais arquivos**, mantém os executores da fila. Com pelo menos três executores, o modo padrão pode antecipar a gravação de trechos de **32 MiB ou mais** se os três primeiros arquivos da fila tiverem pelo menos esse tamanho e o maior deles tiver até o dobro do menor. Nos dois casos, a antecipação no modo padrão depende de indício de leitura em disco no primeiro bloco. O tempo até sincronizar pode diminuir mesmo quando o tempo exibido na janela varia pouco. Veja a [comparação entre 64 e 32 MiB](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/limite-32-mib-btrfs-2026-12-20.md) e os [testes de cópia simultânea](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/lotes-grandes-btrfs-2026-12-20.md).

O GT Files usa a quantidade e os tamanhos dos arquivos para calcular quanto trabalho cabe a cada executor. Os arquivos que mais pesam no lote entram primeiro. Quando termina um arquivo, o executor pega o próximo da fila. Assim, os demais podem continuar mesmo que uma transferência demore. A estimativa serve apenas para organizar a fila. A barra de progresso continua contando os bytes reais dos arquivos.

No Linux, ao copiar de um único volume entre sistemas de arquivos locais conhecidos, o GT Files pode usar menos threads em lotes pequenos. Para uma única pasta de destino, usa até oito executores, respeitando o número de processadores lógicos disponíveis. Com várias pastas, pode usar até dois por processador lógico. As cópias internas do Btrfs seguem o limite próprio de quatro. Veja as [medições da fila de cópia](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/estudos/fila-copia-2026-12-19.md).

No Linux com processador híbrido e `cpu_core` disponível, o GT Files pode preferir os núcleos de desempenho em cópias paralelas, na preparação de muitas pastas e na exclusão de lotes grandes com poucos executores. A preferência respeita os núcleos permitidos pelo sistema. Para desativá-la, inicie com `GT_DISABLE_COPY_AFFINITY=1 ./GTFiles`.

[Medições no Linux](benchmark/README.pt-BR.md) · [Comparações anteriores](https://github.com/germanohs/gtfiles/blob/v2.0.1/docs/benchmark/README.pt-BR.md)

## 10. Unidades, rede e compartilhamento

**Este computador.** O grupo lista os discos, as partições e as unidades USB, montados ou não. Clique em uma unidade desmontada para montar. O menu de contexto oferece **Abrir**, **Abrir em nova aba**, **Desmontar**, **Ejetar com segurança** e **Propriedades**. Volumes criptografados (LUKS) pedem a senha, que vai direto para o `udisks` e nunca é gravada em disco. O botão do grupo atualiza a lista.

**Rede.** O grupo mostra os computadores encontrados na rede local e os atalhos salvos. **Conectar a servidor…** abre o formulário de conexão para SMB, SFTP, NFS, FTP e WebDAV, com servidor, pasta, usuário, domínio e porta. Os atalhos de rede são lembrados, mas as senhas não são gravadas.

**Cópias por SMB, WebDAV e FTP no KDE.** Alguns servidores não aceitam datas ou permissões do Linux. Com o KIO-FUSE, uma cópia pode receber a data do servidor e ficar acessível apenas ao proprietário. O GT Files verifica o tamanho e as permissões informadas pela montagem antes de publicar o arquivo. Se uma movimentação entre volumes não puder preservar os metadados, o original permanece na origem.

**Compartilhar uma pasta.** Em **Propriedades** de uma pasta, a aba **Compartilhar** publica a pasta na rede local pelo Samba: nome do compartilhamento, acesso de convidados e permissão por usuário. **Mostrar o status do Samba** confere se o serviço está instalado e em execução, e **Ver endereços** mostra por quais endereços os outros computadores alcançam a pasta.

## 11. Compactar e extrair (7-Zip)

No menu de contexto de um arquivo compactado: **Extrair aqui** e **Extrair para pasta com o nome do arquivo**.

**Compactar…** abre um diálogo com o nome do arquivo, o formato (7z, zip, tar, gz ou xz), o nível (de Armazenar a Ultra), senha opcional e a opção de criptografar também os nomes dos arquivos. O 7-Zip usa todos os núcleos.

## 12. Propriedades

`Alt+Enter` ou **Propriedades** no menu de contexto.

- **Arquivo ou pasta**: local, tamanho, espaço ocupado em disco, datas de criação, modificação e acesso, permissões e dono. Para pastas, o tamanho e a contagem de arquivos e pastas são calculados em paralelo, e o cálculo pode ser interrompido. Links simbólicos não são seguidos e são contados à parte.
- **Vários itens**: os totais da seleção.
- **Unidade**: capacidade, espaço usado e livre, sistema de arquivos, dispositivo e criptografia.

### Permissões de arquivos e pastas

Selecione um ou mais itens e escolha **Permissões…** no menu do botão direito. Também é possível abrir **Propriedades** com `Alt+Enter` e escolher **Permissões**. Para editar a pasta atual, clique com o botão direito na área vazia da lista e escolha **Permissões da pasta…**.

As linhas **Usuário**, **Grupo** e **Outros** representam o dono de cada item, seu grupo e os demais usuários. Marque **Leitura**, **Gravação** e **Executar** ou, em pastas, **Entrar**. O editor altera as permissões de acesso e mantém o dono e o grupo atuais.

Se os itens tiverem permissões diferentes, o traço na caixa preserva o valor de cada item. Clique para alternar entre permitir, remover e manter. Para definir todas as nove permissões do tipo ativo, digite três dígitos de `0` a `7` em **Modo octal** ou use um dos botões.

| Opção | Pastas | Arquivos |
|---|---|---|
| Privado | `700` | `600` |
| Grupo | `770` | `660` |
| Leitura pública | `755` | `644` |

**Incluir subpastas e arquivos** começa desmarcado. Ao marcar, configure **Pastas** e **Arquivos** separadamente. Por exemplo, para que o grupo possa entrar nas pastas e ler os documentos, use `750` em **Pastas** e `640` em **Arquivos**. Deixe os traços no tipo que deseja preservar.

Confira o alcance em **Revisar alterações** antes de escolher **Aplicar**. A operação usa várias threads em segundo plano, com os limites de leitura e execução da cópia. O painel de operações mostra o progresso e os erros. **Cancelar** interrompe o trabalho restante. As alterações já aplicadas permanecem e `Ctrl+Z` não as desfaz.

O GT Files usa as permissões da sessão atual. Ignora links simbólicos e arquivos especiais. Links físicos para o mesmo arquivo compartilham as permissões.

## 13. Terminal e comandos do cargo

`Shift+F4` abre o terminal na pasta atual. No menu de contexto de uma pasta há **Abrir no terminal** e, em pastas com `Cargo.toml`, os comandos `cargo build`, `cargo build --release`, `cargo clean`, `cargo clean` seguido de `build --release`, `cargo run`, `cargo run --release`, `cargo check`, `cargo test`, `cargo clippy` e `cargo update`, que rodam no terminal com a saída ao vivo. Em **Configurações → Menu das pastas: terminal** você escolhe quais itens aparecem.

## 14. Configurações

Todas as opções valem na hora, sem botão Salvar.

| Grupo | Opções |
|---|---|
| Aparência | tema claro, escuro ou o do sistema; cor de destaque; idioma (português, inglês ou o do sistema); altura das linhas da lista |
| Painel de detalhes | mostrar ou esconder o painel à direita |
| Atualizações (Linux x86-64) | procurar versão nova no GitHub ao abrir; se houver, a barra de status mostra um link para a página de download |
| Colunas da lista de arquivos | mostrar ou esconder Modificado em, Tipo e Tamanho; a ordem e a largura mudam na própria lista |
| Janela | lembrar tamanho e posição |
| Desempenho (threads de E/S) | scanners e workers de cópia e exclusão, perfis prontos, modo de gravação no Linux e intervalo de atualização do progresso |
| Pesquisa | buscar também nas subpastas |
| Painel esquerdo ao abrir o app | quais grupos começam abertos |
| Menu das pastas: terminal | quais comandos aparecem no menu de contexto |
| Arquivo de configuração | onde as preferências são gravadas |

O GT Files lembra o tamanho da janela. No Wayland, o compositor decide a posição. No KDE Plasma, **Criar regra** permite que o KWin restaure essa posição.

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
| `Ctrl+Shift+PageUp`, `Ctrl+Shift+PageDown` | mover a aba ativa para a esquerda ou para a direita |
| `Ctrl+Shift+C` | copiar caminhos como texto |
| `Ctrl+Shift+H` | consultar o histórico de operações |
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

No arquivo de preferências, `ToolbarCommands` guarda a lista dos botões visíveis. A ausência dessa chave aplica o padrão e uma lista vazia oculta todos os botões. `ToolbarOrder` guarda a ordem, inclusive dos botões ocultos. A ausência dessa chave mantém a ordem original. `RecordHistory` controla a gravação de novas operações. Os três ajustes ficam disponíveis pela interface.

- **Preferências**: `GTFiles.conf`, na mesma pasta do executável. Em **Configurações → Arquivo de configuração** dá para escolher a pasta corrente ou uma pasta informada. Se a pasta do executável não aceitar gravação, é usado `~/.config/gt-files/settings.json`. A variável de ambiente `GT_CONFIG` aponta para outro arquivo.
- **Histórico de operações**. Em **Configurações → Histórico de operações**, selecione **Escolher pasta** ou digite um caminho absoluto. **Usar padrão** volta à pasta do executável. Clique em **Aplicar**. A janela passa a usar o novo destino e mostra o caminho completo. Se a pasta do programa não permitir gravação, o padrão usa `$XDG_STATE_HOME/gt-files/history/` ou `~/.local/state/gt-files/history/`.
- O GT Files guarda um banco SQLite por perfil na subpasta privada `Historico`. Se ainda não houver banco nesse destino, ele copia o histórico atual, inclusive o da versão anterior ao usar o padrão pela primeira vez. Um banco existente é aberto sem mesclar registros. A cópia anterior permanece no local de origem.
- **Manter por quantos dias?** Use `0` (padrão) para manter tudo ou um número inteiro positivo. Ao aplicar, ao abrir o programa e a cada hora, o GT Files remove do banco ativo os registros concluídos há mais que o prazo em dias de 24 horas. Isso vale mesmo com a gravação pausada. Os arquivos das operações e os bancos em outras pastas ficam intactos.
- **Registro de erros inesperados**: `~/.local/state/gt-files/last-error.log`.
- **Atalho do menu**: `~/.local/share/applications/br.gt.Files.desktop`.

Atenção: `cargo clean` apaga a pasta `target/` e, com ela, o `GTFiles.conf` que estiver ao lado do executável.

## 17. Limites conhecidos

- A exclusão é sempre permanente. Não há lixeira.
- A interface existe só em português e inglês. As datas aparecem sempre como dia/mês/ano.
- No Explorador, os arquivos de outro programa caem na pasta atual, mesmo quando soltos sobre uma subpasta.
- No Linux, o programa precisa de uma sessão Wayland; não abre no X11.
- No Wayland, lembrar a posição da janela depende de uma regra do KDE.
