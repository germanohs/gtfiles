# Pesquisa, operações e proteção dos dados

[Instruções para agentes](../../AGENTS.md) · [Arquitetura](ARQUITETURA.md) · [Limites](LIMITES.md) · [Validação](VALIDACAO.md)

## Pesquisa direta

1. **Escolha o caminho correto.** O filtro da lista, a busca rápida recursiva e a pesquisa avançada têm critérios diferentes. A [listagem](../../src/app/controller/listing.rs) decide o fluxo. A busca rápida também pode mostrar pastas e links. Na avançada, [CompiledSearchQuery::compile](../../src/core/search_query.rs) valida o pedido antes da varredura.
2. **Filtre antes de abrir.** Respeite nome, datas, subpastas, ocultos e opção de documentos. Sem critério de conteúdo, o leitor de diretórios pode devolver resultados diretamente. Com conteúdo, [SearchRun](../../src/app/search_service/run.rs) envia lotes de `FileSearchMatch` com caminhos e metadados. Mantenha a fila limitada, o envio do último lote parcial e o encerramento dos canais.
3. **Leia o conteúdo atual.** [Busca literal](../../src/app/find_text_worker.rs), [regex por linha](../../src/app/regex_stream.rs), [leitura geral](../../src/app/content_reader/plain.rs) e [documentos](../../src/app/content_reader/documents.rs) têm requisitos distintos. O [pré-filtro](../../src/app/content_prefilter.rs) só pode descartar quando a ausência é certa. Se houver dúvida sobre codificação ou expressão, use o caminho geral.
4. **Compare a saída.** Verifique arquivos encontrados, números das linhas, prévias, posições dos destaques, erros e cancelamento. Duas ocorrências na mesma linha contam uma linha. A [prévia](../../src/core/search_query/preview.rs) pode ser limitada mesmo quando a contagem está completa. Teste também a [exportação](../../src/app/export.rs).
5. **Teste a nova leitura.** Modifique o conteúdo sem mudar o tamanho e restaure a data de modificação. A consulta seguinte deve refletir o novo texto. Cubra UTF-8 dividido entre blocos, BOM, Windows-1252, IBM850, CRLF, binário e documento danificado. Use [search_equivalence](../../tests/integration/search_equivalence.rs) e [encodings](../../tests/integration/encodings.rs).

## Cópia e movimentação

| Etapa | Contrato a preservar | Implementação |
| --- | --- | --- |
| Receber o pedido | Obter os caminhos reais da seleção, validar destino, tratar nomes repetidos e proteger origens já selecionadas. Não assumir que um nome livre continuará livre. | [Controlador](../../src/app/controller/operations.rs), [caminhos](../../src/core/paths.rs) |
| Inventariar | Conservar a relação entre origem e destino, pastas vazias, metadados e identidade dos arquivos. Não seguir links para sair da árvore autorizada. | [Plano](../../src/app/file_operations/plan.rs), [FileSnapshot](../../src/core/file_snapshot.rs) |
| Distribuir | Respeitar o orçamento de E/S, o tipo de volume e o cancelamento. Confira a fila de pequenos arquivos e o caminho de arquivos grandes ao mudar uma regra comum. | [Agendamento](../../src/app/file_operations/copy_schedule.rs), [fila](../../src/app/file_operations/small_pipeline.rs), [cópia](../../src/app/file_operations/copy.rs) |
| Gravar e publicar | Revalidar origem aberta, diretório de destino e possível substituição. Preservar os temporários e a publicação segura previstos para cada estratégia. Remover somente recursos criados pela própria tentativa. | [Validação](../../src/app/file_operations/validate.rs), [descritores Unix](../../src/platform/unix_copier.rs), [publicação](../../src/platform/linux/copier/entries.rs) |
| Finalizar | Conferir contagem de bytes, arquivos, diretórios, erros, cancelamento e os pares realmente concluídos. Diferenciar progresso em trânsito de itens confirmados. | [Progresso](../../src/core/operation_progress.rs), [itens criados](../../src/app/file_operations/created.rs), [eventos](../../src/app/controller/events/operations.rs) |

No mesmo sistema de arquivos, o [movimento](../../src/app/file_operations/moving.rs) pode usar `renameat2` com `RENAME_NOREPLACE` quando o nome está livre. Em outro volume ou em uma mescla, `copy_then_delete` só passa à remoção depois de conferir o inventário completo, a ausência de erros e cancelamento e a sincronização do destino. Preserve a fase `Syncing`. Se houver uma falha, confira o que já foi movido e quais origens ainda existem.

**Cenário decisivo:** depois do inventário, troque um diretório de destino por um link para outra pasta temporária. O item externo deve ficar intacto. Repita com uma origem modificada antes da remoção e confirme que ela é preservada. Veja [races](../../tests/integration/races.rs), [links](../../tests/integration/links.rs) e [moves](../../tests/integration/moves.rs).

## Exclusão e desfazer

A exclusão confirmada é permanente. [delete.rs](../../src/app/file_operations/delete.rs) trabalha com o inventário, valida os arquivos e remove diretórios na ordem adequada. Evite substituir esse fluxo por uma remoção recursiva indiscriminada. Em caso de alteração concorrente, conserve entradas novas ou modificadas e comunique a ocorrência.

O [desfazer](../../src/gui/undo.rs) depende do que terminou de fato. Antes de reverter uma cópia, verifique se o destino continua elegível. Guarde os nomes finais escolhidos sob conflito. O histórico de operações registra o que ocorreu; ele não recupera o conteúdo apagado.

## Preferências, histórico e integrações

- **Preferências.** [settings_store](../../src/app/settings_store.rs) resolve `--config`, `GT_CONFIG`, o arquivo âncora e o local selecionado. Preserve a leitura de perfis antigos e os valores padrão de [ExplorerSettings](../../src/core/settings.rs). Teste caminho inacessível e reabertura.
- **Histórico.** Isole a E/S no [worker](../../src/app/history/worker.rs). O [banco SQLite](../../src/app/history/store.rs) confere `application_id` e `user_version`. Para mudanças de esquema, defina migração transacional e teste banco antigo, arquivo de outro programa, duas janelas e retenção. Use parâmetros nas [consultas](../../src/app/history/store/query.rs).
- **Credenciais e privilégios.** Valide URI, usuário e domínio. Reutilize [TempSecretFile](../../src/platform/linux/network/credentials.rs) quando aplicável: permissões `0600` e limpeza ao sair do escopo. Não envie senhas em argumentos, logs, capturas ou histórico. Preserve o escopo de [elevação](../../src/platform/linux/elevation.rs) e trate a recusa do usuário.
- **Ferramentas externas.** Passe argumentos separados a `Command`, trate nomes iniciados por hífen, executável ausente, erro de saída e cancelamento. Confira [ferramentas](../../src/platform/tools.rs) e [compactação](../../src/app/archive.rs). Teste em pastas descartáveis, sem montar volumes reais nem alterar compartilhamentos pessoais.
