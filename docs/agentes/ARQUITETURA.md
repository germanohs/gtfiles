# Arquitetura do GT Files

[Instruções para agentes](../../AGENTS.md) · [Operações e dados](OPERACOES.md) · [Validação](VALIDACAO.md)

## Onde implementar

| Responsabilidade | Entrada | O que pertence aqui |
| --- | --- | --- |
| Inicialização | [main.rs](../../src/main.rs), [lib.rs](../../src/lib.rs), [gui.rs](../../src/gui.rs) | Alocador, diagnóstico de pânico, seleção da feature `gui`, preferências, janela e histórico. |
| Apresentação | [gui/app.rs](../../src/gui/app.rs), [páginas](../../src/gui/pages.rs) | `GtApp`, navegação visual, foco, comandos, diálogos e atualização da tela. |
| Coordenação | [app/controller.rs](../../src/app/controller.rs), [app/state.rs](../../src/app/state.rs) | `ExplorerController`, `AppState`, estado por aba, tarefas ativas e envio de eventos. |
| Serviços | [app.rs](../../src/app.rs) | Listagem, pesquisa, operações, exportação, leitura de conteúdo, histórico e preferências. Devem funcionar sem uma janela. |
| Tipos e algoritmos | [core.rs](../../src/core.rs) | Consultas, modelos, caminhos, ordenação, filtros, progresso, concorrência e configurações. |
| Integração com o sistema | [platform.rs](../../src/platform.rs), [Linux](../../src/platform/linux.rs) | Descritores, operações Unix, armazenamento, rede, processos externos e elevação. |

Os módulos são organizados em `nome.rs` e `nome/filho.rs`. Declare o filho no módulo pai e exponha só a API necessária. Há adaptações de caminhos e metadados em [core/paths.rs](../../src/core/paths.rs) e [core/file_snapshot.rs](../../src/core/file_snapshot.rs) que usam `platform`. Mantenha as chamadas específicas do Linux encapsuladas nos adaptadores. Evite dependências de `gui` em `core`, `app` ou `platform`.

## Do comando à tela

1. `gui::run` carrega as preferências, cria `AppState` e `GtApp` e inicializa o histórico. `GtApp::connect` associa a janela ao mecanismo de notificação.
2. Uma [ação](../../src/gui/app/actions.rs) ou [tecla](../../src/gui/app/shortcuts.rs) coleta a escolha do usuário. O controlador valida o pedido e inicia o trabalho. A janela continua disponível para navegar e cancelar.
3. A tarefa envia um [UiEvent](../../src/app/state/event.rs) pelo `EventSender`. O envio acorda a janela. Em [eventos do controlador](../../src/app/controller/events.rs), `poll_events` drena o canal, `apply_event` valida a resposta e `EventOutcome` reúne os efeitos visuais.
4. [GtApp::pump_events](../../src/gui/app/events.rs) trata os efeitos: atualizar lista, mostrar conflito, exibir erro ou concluir uma tarefa. A montagem da tela ocorre em `View::view`.

**Exemplo de resposta atrasada:** a pessoa abre A, inicia uma pesquisa e troca para B. Uma resposta de A chega depois. [invalidate_load](../../src/app/controller/listing.rs) invalida a carga anterior; o controlador compara `version` com `load_version` e descarta a resposta antiga. Preserve a liberação dos resultados descartados. Uma cópia em andamento tem identificador próprio e pode continuar depois da troca de aba.

## Caminhos de alteração

| Pedido | Siga nesta ordem | Como observar o efeito |
| --- | --- | --- |
| Mudar navegação ou listagem | [Navegação](../../src/app/controller/navigation.rs) → [carga](../../src/app/controller/listing.rs) → [diretório](../../src/app/directory.rs) → [evento](../../src/app/controller/events/listing.rs) → [lista](../../src/gui/filelist.rs) | Abra duas pastas rapidamente. A segunda deve permanecer ativa, mesmo se a primeira terminar por último. |
| Adicionar um critério de pesquisa | [Formulário](../../src/gui/pages/search/form.rs) → [SearchForm::to_request](../../src/gui/pages/search.rs) → [SearchRequest e compilação](../../src/core/search_query.rs) → [serviço](../../src/app/search_service.rs) → [leitores](../../src/app/search_service/run.rs) | Compare a API e a tela. Verifique consulta vazia, valor inválido, cancelamento e limpeza dos critérios. |
| Mudar transferência | [Controlador](../../src/app/controller/operations.rs) → [serviço](../../src/app/file_operations.rs) → [plano](../../src/app/file_operations/plan.rs) → [copiador](../../src/platform/linux/copier.rs) → [eventos](../../src/app/controller/events/operations.rs) | Confronte a árvore final com o inventário, inclusive após conflito e interrupção. |
| Adicionar preferência | [ExplorerSettings](../../src/core/settings.rs) → [leitura e escrita](../../src/app/settings_store.rs) → [página](../../src/gui/pages/settings.rs) → componente consumidor | Carregue um perfil antigo, altere o valor, reinicie e confira a persistência. |
| Alterar histórico | [Registro](../../src/app/history.rs) → [fila](../../src/app/history/worker.rs) → [banco](../../src/app/history/store.rs) → [consulta](../../src/app/history/store/query.rs) → [tela](../../src/gui/pages/operations/history.rs) | Compare paginação, retenção e falha de acesso ao banco sem bloquear outras operações. |

## Identidade dos dados

- **Listagem:** `all_items` armazena os itens; `visible` relaciona a posição filtrada e ordenada ao item original. Converta a seleção antes de agir. O deslocamento da linha pode mudar após ordenar.
- **Pesquisa:** [ResultRows](../../src/core/search_results.rs) representa cabeçalhos, linhas de texto e separadores. Só um resultado associado ao arquivo pode fornecer o caminho de uma operação. Confira também a [exportação](../../src/app/export.rs).
- **Tarefas:** use eventos de progresso e conclusão para operações longas. Para uma consulta visual com uma única resposta, reutilize [Request](../../src/gui/background.rs). Descartar o receptor impede aplicar uma resposta antiga; o trabalho já iniciado pode continuar.

Se o caminho mudar, atualize esta tabela e o [mapa técnico do prompt](../PROMPT-IA.pt-BR.md#2-mapa-do-programa). Para a alteração em si, siga as [regras de Rust](RUST.md) e os [padrões da interface](INTERFACE.md).
