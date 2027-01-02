# Rust e padrões de código

[Instruções para agentes](../../AGENTS.md) · [Arquitetura](ARQUITETURA.md) · [Bibliotecas](BIBLIOTECAS.md) · [Validação](VALIDACAO.md)

## Forma e organização

- Use Rust estável, edição **2024**. O [manifesto](../../Cargo.toml) define nomes, recursos e perfis. Confira a versão efetiva com `rustc -V` e `cargo -V`. A edição por si só não estabelece a versão mínima suportada pelo conjunto de dependências.
- Siga `rustfmt`: `snake_case` para arquivos, módulos e funções; `UpperCamelCase` para tipos e variantes; `SCREAMING_SNAKE_CASE` para constantes. Preserve o vocabulário da área, por exemplo `SearchRequest`, `FileSearchMatch` e `OperationResult`. Nos testes, siga o idioma e a organização do módulo vizinho.
- Prefira funções pequenas com uma responsabilidade. Mantenha arquivos novos abaixo de 500 linhas; quando uma responsabilidade crescer, extraia um módulo com testes próprios. Evite reformatar código alheio à tarefa.
- Comece com visibilidade privada. Amplie para `pub(super)`, `pub(in crate::...)` ou `pub(crate)` conforme o consumidor. Revise usos em [testes de integração](../../tests/integration/main.rs) antes de alterar uma API pública.
- Use `//!` para explicar o papel do módulo e `///` para contratos relevantes. Documente unidades, invariantes, situações de erro e o motivo de uma otimização. Remova imports, ramos e testes exclusivos de um recurso retirado.

## Tipos, limites e erros

| Situação | Convenção do projeto | Referência |
| --- | --- | --- |
| Nome, caminho ou argumento Unix | Receba `&Path` ou `&OsStr` e guarde `PathBuf` ou `OsString` quando precisar de posse. Restrinja `to_string_lossy()` à apresentação ou à comparação textual prevista. Preserve os bytes do caminho usado na operação. | [Caminhos](../../src/core/paths.rs), [validação](../../src/app/file_operations/validate.rs) |
| Valores de formulário, arquivo de configuração ou URI | Valide na fronteira. Use enums, valores padrão compatíveis e `normalize` quando a preferência admitir ajuste. Uma consulta inválida deve informar o campo com problema. | [Consulta](../../src/core/search_query.rs), [preferências](../../src/core/settings.rs), [rede](../../src/core/network_models.rs) |
| Falha de E/S ou de domínio | Propague `io::Result` ou o erro de domínio com `?`. Reutilize `thiserror` quando as variantes orientam a decisão. Conserve a causa e o contexto sem expor dados sensíveis. | [ContentReadError](../../src/app/content_reader.rs), [SearchQueryError](../../src/core/search_query.rs) |
| Valores ausentes, ignorados ou cancelados | Use `Option` para ausência prevista; preserve a distinção entre arquivo sem acerto, binário, erro de leitura, cancelamento e resultado truncado. | [Leitura dos lotes](../../src/app/search_service/run.rs) |
| Contagem, deslocamento e texto | Especifique bytes, caracteres, linhas ou arquivos. Verifique conversões de tamanho e somas. Corte `str` apenas em fronteiras UTF-8 válidas. | [Prévias](../../src/core/search_query/preview.rs), [linhas](../../src/app/find_text_worker/lines.rs) |

Em produção, use `unwrap` ou `expect` apenas quando puder explicar por que a falha é impossível naquele ponto. Trate entradas externas, permissões, valores desconhecidos e arquivos que mudam durante a leitura como situações esperadas. Em testes, asserções explícitas e `unwrap` ajudam a localizar o passo que falhou.

## Concorrência e desempenho

1. Comece pelo trabalho já feito em [parallel.rs](../../src/core/parallel.rs). `walk_roots` percorre diretórios e `for_each_batched` divide fatias entre threads com estado reutilizável. `IoJob::budget` ajusta o orçamento quando há tarefas simultâneas.
2. Reaproveite o [CancelToken](../../src/core/operation_progress.rs). Verifique-o entre lotes, em laços demorados e antes de efeitos irreversíveis. Trate fechamento dos canais e falha ao criar uma thread. O cancelamento deve permitir que produtores e consumidores terminem.
3. Para grandes volumes, use filas limitadas, dados emprestados e buffers por leitor. Evite clonar a coleção inteira, criar uma thread por arquivo ou manter uma trava durante E/S e callbacks. Justifique a ordenação de memória usada para compartilhar estado entre threads.
4. Mantenha trabalho caro fora de `View::view`. Para otimizar, registre o cenário de referência e compare no mesmo perfil. Confira o resultado completo, inclusive erros, prévias, destaques e progresso.

## Código de baixo nível

O [lint de `unsafe`](../../Cargo.toml) é `clippy::undocumented_unsafe_blocks`. Antes de cada bloco, escreva `// SAFETY:` explicando por que os descritores são válidos, a memória está viva e acessível e tamanhos e ponteiros atendem ao contrato da chamada. Inclua os riscos que se aplicam ao caso.

- Mantenha as chamadas a `libc` junto das abstrações em [platform](../../src/platform.rs). Verifique retornos, preserve o erro do sistema e deixe a posse de descritores e temporários explícita.
- Um arquivo mapeado pode mudar enquanto é lido. Revise [operações Unix](../../src/platform/unix_fs_ops.rs) e [decodificação em blocos](../../src/app/content_reader/plain.rs) antes de mudar a vida útil dos dados ou assumir que continuam sendo UTF-8 válido.
- Ao alterar uma otimização específica do Linux, cubra também o caminho alternativo quando o sistema de arquivos rejeita a operação. Nunca desative um lint ou uma verificação de integridade apenas para passar nos testes.
