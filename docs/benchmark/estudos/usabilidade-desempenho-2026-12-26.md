# GT Files 2 · Usabilidade e desempenho

**26 de dezembro de 2026** · [Índice de estudos](../README.pt-BR.md) · [Manual](../../MANUAL.pt-BR.md)

Esta revisão do GT Files 2.0.0 é exclusiva para Linux. As medições no mesmo computador mostraram ganhos ao exibir listas grandes e ordenar resultados. O tempo de abertura da janela, as pausas mais longas durante a navegação e a duração das cópias variaram conforme a carga.

## O que foi verificado

| Ambiente | Casos distintos aprovados | Cobertura |
|---|---:|---|
| Linux x64 | 422 | 412 testes funcionais, incluindo área de transferência Wayland e regra do KWin, e 10 testes de carga ou medição |
| Linux sem interface | 231 | Parte da mesma cobertura com os recursos gráficos desativados |
| Kit de interface | 12 | Biblioteca, idioma e galeria de exemplos |

Os [casos do GT Files](gtfiles-2026-12-26/testes.csv) incluem os testes opcionais chamados separadamente. As configurações compartilham casos. A contagem de execuções no CSV corresponde a uma bateria por configuração. Os 412 casos funcionais passaram em depuração e em modo otimizado. Repetimos os mesmos 412 com AddressSanitizer e detecção de vazamentos, sem erros. O Clippy passou com e sem os recursos gráficos.

- **Duplicar** agora aparece no menu da lista, da árvore de pastas e dos resultados. O teste incluiu um documento com extensão, nome já ocupado, pasta com subpasta vazia, seleção mista e resultados vindos de pastas diferentes. Cada cópia ficou ao lado da sua origem. Um único desfazer reverteu o lote.
- **Na janela do executável de distribuição**, o clique direito mostrou a opção **Duplicar** para um arquivo e uma pasta. Foram criados `Relatório (2).txt` e `Aplicativo (2)/src/main.rs`. As cópias e os originais coincidiram byte a byte. Após fechar e reabrir o aplicativo, o perfil **Maquina DEV** manteve os limites de cópia e exclusão.
- **Falhas** incluíram cancelamento, destino cheio ou somente leitura, nomes não UTF-8, colisões, links, seleções sobrepostas, falha parcial e interrupção de cópias grandes para Btrfs. A duplicação com falhas preservou os originais, registrou os itens concluídos e deixou as falhas visíveis.
- **Compilação** aceita somente o alvo Linux. Verificamos que o projeto rejeita outros dois sistemas de destino com e sem interface, antes de alterar a versão ou a data. O executável para Linux x86-64 requer símbolos de até `GLIBC_2.35`.

## Conferência da versão exclusiva para Linux

Em uma execução do teste otimizado `lista_enorme`, o primeiro quadro levou 3,0 ms com 10 mil itens, 3,3 ms com 100 mil e 6,4 ms com 1 milhão. A busca literal em 10 mil arquivos retornou os mesmos 2 mil resultados, com a mesma assinatura, com o índice opcional ligado e desligado. As cópias para Btrfs passaram nas verificações de conteúdo e de interrupção.

## Listas e busca

As comparações a seguir foram feitas no Linux durante a revisão de desempenho, antes da remoção do suporte a outros sistemas. As colunas “inicial” e “revisada” se referem àquela etapa. Os tempos da conferência acima vêm de uma única execução e ficam fora dessas medianas.

O teste `lista_enorme` entrega os itens em memória ao Rune. O relógio começa depois de montar os dados. Cada passagem mede o primeiro quadro da lista, 120 rolagens, 60 teclas para baixo e End. Este tempo exclui a leitura do disco e a apresentação física do quadro no monitor.

| Sistema e itens | Primeiro quadro inicial → revisado | Seta para baixo, mediana inicial → revisada |
|---|---:|---:|
| Linux · 10 mil | 3,95 → 3,65 ms | 3,25 → 1,66 ms |
| Linux · 100 mil | 10,40 → 4,25 ms | 3,25 → 1,70 ms |
| Linux · 1 milhão | 91,10 → 7,90 ms | 3,29 → 1,77 ms |

Os 14 pares alternaram qual versão rodou primeiro. A tabela traz as medianas dos pares. [Listas por rodada](gtfiles-2026-12-26/listas.csv)

A lista longa agora agrupa linhas em blocos e mantém a altura exata do último bloco. O ganho no primeiro quadro foi maior em 100 mil e 1 milhão de registros. Em 100 mil itens, a mediana do pior tempo das 60 setas aumentou de 4,98 para 5,91 ms.

A rolagem da pesquisa mediu 200 quadros por execução. A mediana caiu de 1,85 para 1,63 ms entre 149.999 linhas. [Rolagem por rodada](gtfiles-2026-12-26/rolagem-busca.csv)

## Ordenação e leitura de pastas

Na lista grande, o programa reconhece nomes já em ordem e inverte uma sequência estritamente decrescente, preservando os empates. Para os demais nomes, agrupa referências ao nome e ao tipo do item enquanto ordena. Na coluna Local, calcula o diretório de cada caminho uma vez. Filtros estreitos evitam criar chaves para a lista inteira.

| 100 mil registros no Linux | Quatro threads | 32 threads |
|---|---:|---:|
| Ordenação por nome | 17,51 → 10,70 ms | 5,14 → 3,85 ms |
| Ordenação por local | 44,59 → 20,70 ms | 14,81 → 7,25 ms |
| Preparação das linhas de resultado por local | 44,65 → 22,70 ms | 16,10 → 8,38 ms |

Medianas de 12 pares após um par de aquecimento. Cada número por execução usa 11 repetições cronometradas de `bench_explorer`. A referência independente verificou os dois sentidos, pastas antes de arquivos, acentos, caixa, empates, filtros e caminhos com bytes distintos no Unix. [Ordenação por rodada](gtfiles-2026-12-26/ordenacao.csv)

A leitura isolada dos metadados de 100 mil arquivos vazios em tmpfs, com 32 threads e 13 rodadas, passou de 43,9 para 43,6 ms. O pico de memória residente do processo passou de 55,1 para 49,2 MiB. Essa amostra mede a leitura antes da ordenação. [Leitura por rodada](gtfiles-2026-12-26/leitura.csv)

Em um teste separado, o mesmo leitor alimentou cada versão do ordenador com pastas reais de 100 mil arquivos. Na pasta com nomes sequenciais no tmpfs, ordenar com quatro threads passou de 0,69 para 0,67 ms e o pico ficou perto de 45 MiB. No Btrfs com nomes embaralhados, a mediana caiu de 10,43 para 8,37 ms com quatro threads. Com 32, subiu de 4,35 para 4,69 ms e o pico foi de 54,57 para 57,84 MiB. A projeção temporária tem custo de memória. A série alternou as implementações em ordem pseudoaleatória durante 11 rodadas após aquecimento. [Pastas reais](gtfiles-2026-12-26/pastas.csv)

## Pesquisa de conteúdo

A pesquisa padrão lê os arquivos diretamente. Não há indexação por SQLite. O reconhecimento de um cabeçalho de banco permite pular binários durante a busca em texto. No Linux, o índice opcional grava bitmaps de trigramas em um formato próprio. Um teste em ambiente vazio confirmou que a busca direta não criou cache. Desativar o índice depois de uma pesquisa manteve os dados do cache intactos.

Em 100 mil arquivos, 50 execuções combinaram cinco tipos de consulta, cinco repetições e duas configurações do índice. As contagens e os resumos dos resultados coincidiram em todos os pares. A primeira consulta literal com criação do índice levou 226,28 ms. A mediana das cinco consultas literais, incluindo a primeira, passou de 36,68 ms na leitura direta para 26,28 ms com a opção ligada. O índice atende apenas consultas compatíveis. A expressão regular continuou pela leitura normal. Uma alteração com o mesmo tamanho e horário de modificação também foi detectada. [Consultas por rodada](gtfiles-2026-12-26/busca.csv)

## Janela, recarga e uso contínuo

Os testes da janela usaram os executáveis de distribuição no KWin virtual. O relógio acompanhou o protocolo Wayland. O primeiro buffer pode preceder o fim da leitura da pasta. Uma medição de quadro interno não prevê o tempo de abertura da aplicação.

Abertura de uma pasta de 100 mil arquivos em tmpfs, em duas séries de 11 pares, descartado o primeiro par de cada. Na primeira, com outras tarefas concorrentes, a mediana até o primeiro buffer foi de 33,41 para 36,78 ms. A CPU nos primeiros três segundos passou de 585 para 635 ms e o RSS de 255,25 para 253,01 MiB. Na repetição com menos tarefas concorrentes, as medianas foram 50,24 → 46,90 ms até o primeiro buffer, 635,00 → 615,00 ms de CPU e 255,30 → 253,28 MiB de RSS. [Abertura](gtfiles-2026-12-26/abertura.csv) · [Repetição](gtfiles-2026-12-26/abertura-controle.csv)

- **Em repouso**, três pares de 60 segundos com uma pasta vazia produziram 781, 450 e 656 buffers na versão inicial. Na revisada foram 3 em cada execução. A lista lateral passou a ignorar notificações que não alteram os volumes exibidos. [Amostras de repouso](gtfiles-2026-12-26/repouso.csv)
- **Com 100 mil itens**, Ctrl+A passou de 4,15 para 2,22 ms até o próximo buffer. Após F5 com tudo selecionado, a mediana da maior pausa entre mudanças de quadro caiu de 40,29 para 26,35 ms. Sem seleção, caiu de 31,91 para 26,56 ms. Foram quatro pares, alternando os executáveis, com oito ciclos por execução e descarte do primeiro. [Recarga por ciclo](gtfiles-2026-12-26/atualizacao.csv)
- **Uso contínuo** alternou rolagem, navegação, abas, seleção e recarga a cada seis segundos em uma pasta de 100 mil itens. As revisões intermediárias completaram 60, 30 e 15 minutos. O executável revisado completou mais 15 minutos e encerrou com código zero. Nos 22 segundos de repouso antes de fechar, o processo consumiu 20 ms de CPU. Terminou a observação com 51 descritores e 42 threads. A máquina usou swap durante parte do teste. A queda do RSS isoladamente não comprova que o processo liberou a memória. [Uso contínuo por ciclo](gtfiles-2026-12-26/uso-continuo.csv)

## Perfil Maquina DEV

O perfil limita a concorrência de cópia e exclusão para deixar recursos livres para compilar. No computador com 32 threads lógicas, a janela gravou 8 leitores e 4 executores para cada operação. A conferência da distribuição confirmou esses valores após reabrir a janela.

Enquanto seis processos compilavam em paralelo a biblioteca `memchr`, o teste comparou oito combinações de limites em ordem sorteada. Foram nove rodadas em cada direção entre dois SSDs, com 10 mil arquivos de 4 KiB em 100 subpastas, 144 medições e 219 compilações concluídas. A CPU soma o tempo de usuário e de sistema do processo de teste de cópia e exclusão.

| Direção | CPU padrão → DEV | Cópia padrão → DEV | Exclusão padrão → DEV |
|---|---:|---:|---:|
| ext4 → Btrfs | 569,1 → 559,4 ms | 99 → 97 ms | 136 → 139 ms |
| Btrfs → ext4 | 332,4 → 267,3 ms | 29 → 41 ms | 18 → 28 ms |

O perfil permaneceu opcional. Nas duas direções o tempo de CPU ficou menor, mas a duração aumentou na volta para ext4. O teste não mediu quanto o projeto do usuário levaria para compilar. [Perfis por rodada](gtfiles-2026-12-26/perfil-dev.csv)

## Navegação durante cópias

No Linux, com três abas, o perfil Maquina DEV e gravação contínua, o teste copiou os dados em uma aba e navegou em outra com End, Home, setas, Page Up e Page Down. Cada nome e cada conteúdo foi conferido no destino por listagem e SHA-256.

| Origem → destino | Dados | Mediana até o próximo buffer | P95 | Máximo |
|---|---:|---:|---:|---:|
| ext4 → Btrfs | 100 mil × 1 KiB | 7,19 ms | 17,91 ms | 20,56 ms |
| Btrfs → ext4 | 10 mil × 4 KiB | 5,88 ms | 16,47 ms | 20,88 ms |
| Btrfs → ext4 | 4 × 256 MiB | 7,81 ms | 19,03 ms | 26,05 ms |
| ext4 → Btrfs | 4 × 256 MiB | 5,36 ms | 17,41 ms | 21,03 ms |

O intervalo vai do envio da tecla até o primeiro buffer anexado após a recepção, antes da tecla seguinte. Houve correspondência para as 240 teclas. Em 15 amostras o processo tinha um descritor aberto para escrita no destino no instante da tecla. Uma transferência curta pode terminar antes da navegação. Outros eventos da interface também podem gerar um quadro. [Resumo por cópia](gtfiles-2026-12-26/copia.csv) · [Medições de teclado](gtfiles-2026-12-26/teclas.csv)

Em três execuções adicionais, cada uma com uma nova cópia de 100 mil arquivos e 150 teclas a intervalos de 40 ms, houve correspondência para 450 de 450 teclas. A mediana foi 11,49 ms, o P95 foi 19,73 ms e o máximo foi 35,14 ms. Nas 60 amostras com descritor de gravação aberto, a mediana foi 13,01 ms e o máximo foi 20,18 ms. [Navegação rápida](gtfiles-2026-12-26/teclas-rapidas.csv)

## Rede e memória

Nove cenários usaram serviços locais numa rede isolada, com SMB, WebDAV, FTP e SFTP. Foram conferidas leituras, escritas, destinos somente leitura e recusas esperadas, conforme o protocolo. O motor identifica a montagem KIO-FUSE pelo descritor. No FTP prepara o temporário vazio antes de escrever. Em protocolos sem suporte a datas POSIX, só admite essa limitação em cópias que mantêm o original e passam pelas verificações de sincronização, tamanho e modo. As condições para mover permanecem mais restritivas.

Os testes de SFTP com OpenSSH passaram, incluindo a transferência de um arquivo de 8 MiB e a substituição de um arquivo existente. O acesso a servidores externos e serviços de nuvem com credenciais reais ficou fora da bateria local.

Na etapa de comparação, o Valgrind executou 11 casos da interface e de ordenação. Os 11 passaram, com zero bytes definitivamente ou indiretamente perdidos. A execução com `rune-kit-core` otimizado registrou 54 avisos de salto condicional em três pontos de `apply_popup_surface`. Com a otimização desse componente desativada, a mesma bateria registrou zero erros. Os dois controles ainda classificaram 57.264 bytes como possivelmente perdidos. Isso não comprova ausência de falhas na dependência otimizada.

O teste isolado do calendário escolheu a data e devolveu o foco nos dois executáveis de teste. O Valgrind 3.25.1 registrou 168 avisos em nove pontos na versão inicial e 30 em três pontos na revisão. Os três pontos restantes aparecem no cálculo do desfoque de um menu no Rune.

Um programa separado em Rust seguro, sem GT Files nem Rune, repetiu 32 vezes o mesmo padrão de `Option<f32>::map_or` com valor ausente na pilha. Com os níveis de otimização 2 e 3, o Valgrind apontou 96 avisos nos três desvios que antecedem a escolha do valor padrão. Sem otimização registrou zero. As 160 verificações por execução passaram nos três níveis. O resultado sugere um efeito da geração de código e mantém em aberto a análise da dependência. [Controles de memória](gtfiles-2026-12-26/memoria.csv)

## Condições e limites

O computador usou um Core i9-14900HX com 32 threads lógicas, Rust 1.101.0, CachyOS x86-64, kernel 7.4.0 e KWin 6.8.4. Os testes usaram dados sintéticos e configurações isoladas. As compilações preservaram `VERSION` e `BUILD_DATE`. Os testes não substituem uma sessão com usuários, medições de apresentação em monitor físico, ensaios com dispositivos removíveis nem testes em todas as máquinas e servidores.

Para repetir os casos do repositório sem alterar a versão, defina `GT_NO_BUMP=1`. Rode `cargo test --locked --tests`, `cargo test --locked --no-default-features --tests` e `cargo clippy --locked --all-targets --all-features -- -D warnings`. Para a medição em memória, use `cargo test --release --locked --lib lista_enorme -- --ignored --nocapture`. Para a ordenação, use `cargo test --release --locked --test bench_explorer -- --ignored --nocapture`. Os outros testes de carga dependem de pastas temporárias e das variáveis indicadas em `tests/bench_*.rs`.
