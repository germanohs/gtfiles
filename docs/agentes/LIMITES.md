# Limites conhecidos e diagnóstico

[Instruções para agentes](../../AGENTS.md) · [Operações e dados](OPERACOES.md) · [Versões verificadas](VERSOES-2027-01-02.md)

Referência: árvore local **2.0.13**, conferida em **02/01/2027 (UTC)**. Os limites abaixo têm causas diferentes. Identifique se o sintoma afeta a consulta, o resultado, a apresentação ou o ambiente antes de modificar uma constante.

## Ambiente e uso

| Sintoma | Explicação e verificação |
| --- | --- |
| Não abre no X11 ou em outro sistema | [build.rs](../../build.rs) exige Linux. A [janela](../../src/gui.rs) usa Wayland. A compilação sem `gui` permite testar a biblioteca; o [binário](../../src/main.rs) informa a ausência de interface e encerra. |
| O executável local não funciona em outra máquina | A [configuração local](../../.cargo/config.toml) para x86-64 pode usar instruções da CPU da máquina. O [script de distribuição](../../scripts/release/build.sh) gera código x86-64 genérico e rejeita binários que exijam glibc superior à 2.35. O pacote requer glibc 2.35 ou mais recente. |
| Arquivo apagado não aparece na lixeira | A exclusão é permanente e requer confirmação. Não conte com o histórico ou com desfazer para restaurar um arquivo excluído. Veja o [manual](../MANUAL.pt-BR.md#17-limites-conhecidos). |
| Soltar sobre uma subpasta copia para a pasta atual | No Explorador, arquivos arrastados de outro programa vão para a pasta atual. Abra a subpasta desejada antes de soltar. Veja [arrastar e soltar](../../src/gui/dragdrop.rs). |
| Posição da janela ou idioma diferente do esperado | A restauração da posição depende de regra do KDE no Wayland. A interface oferece português e inglês e usa datas em dia/mês/ano. Veja [preferências](../../src/gui/pages/settings.rs) e [idiomas](../../src/i18n.rs). |
| PDF digitalizado não retorna o texto visível | [pdftotext](../../src/platform/tools.rs) precisa de uma camada de texto. Uma imagem escaneada requer OCR prévio. O extrator tem prazo de 5 minutos. Confira `command -v pdftotext` e se a busca em documentos está ativa. |
| Compactação, montagem ou rede indisponível | Verifique os [programas opcionais](BIBLIOTECAS.md#programas-do-sistema) e as permissões da sessão. Um comando encontrado no `PATH` ainda pode depender de um serviço ou de autorização. |

## Pesquisa e apresentação

| O que é limitado | Valor atual e consequência | Fonte |
| --- | --- | --- |
| Resultados sem filtro de conteúdo | Até **1.000.000** de itens. Se houver mais, o resultado é marcado `truncated`. A busca com conteúdo não usa esse teto; conjuntos extensos podem consumir mais memória. | [Serviço](../../src/app/search_service.rs), [contadores](../../src/app/search_service/counters.rs) |
| Texto da consulta | Literal de uma linha: **32.768 caracteres**. Expressão booleana: **32.768 caracteres** e **64 níveis** de parênteses. Esses valores não especificam o tamanho de uma regex. | [Consulta](../../src/core/search_query.rs), [booleano](../../src/core/search_query/boolean.rs) |
| Prévia | Até **200 linhas por arquivo**, com até **512 caracteres por linha**. A contagem de linhas continua. Em um teste com `alfa alfa` em 210 linhas, houve 210 linhas encontradas e 200 prévias. | [Prévias](../../src/core/search_query/preview.rs), [leitor literal](../../src/app/find_text_worker/lines.rs) |
| Texto integral e blocos | `MAX_TEXT_CHARACTERS` vale **32.000.000** de caracteres. A extração de PDF pode devolver só o início do texto. A leitura de texto simples em blocos pode continuar além desse tamanho. Há um caso de perda de correspondência descrito abaixo. | [Leitor](../../src/app/content_reader.rs), [blocos](../../src/app/content_reader/plain.rs) |
| Leitores de conteúdo | **1 a 64** por pedido. A quantidade efetiva pode diminuir quando há tarefas simultâneas. Não é um limite global de threads do processo. | [Compilação](../../src/core/search_query.rs), [IoJob](../../src/core/parallel.rs) |
| Mensagens de erro | Uma operação mantém até **2.000** mensagens detalhadas no registro em memória; o histórico persiste até **200** ocorrências do resultado. Consulte também o contador de erros. | [Registro da operação](../../src/app/file_operations.rs), [histórico](../../src/app/history.rs) |

## Desenvolvimento e validação

- **Compatibilidade do compilador:** o [manifesto](../../Cargo.toml) usa a edição 2024 e não declara `rust-version`. A árvore foi testada com Rust 1.101.0. Para afirmar suporte a um compilador mais antigo, verifique as dependências e execute as duas suítes nesse compilador.
- **Automação:** nesta revisão não há fluxos de GitHub Actions em `.github/workflows/`. Use o [roteiro local](VALIDACAO.md#verificação-de-código) e registre os resultados. Os testes automatizados não cobrem sozinhos seletores nativos, integração com a sessão Wayland ou todas as combinações de volumes.
- **Compilação local:** `cargo rapido` depende de um perfil fora do repositório. Em outra máquina, siga as [alternativas sem o perfil](VALIDACAO.md#ambiente). Na compilação de produção verificada, o LLD emitiu um aviso sobre `--icf=safe` e `SHT_LLVM_ADDRSIG` em `libcompiler_builtins`; o executável foi gerado.

## Reprodução de uma falha em regex multilinha

**Confirmada na 2.0.13:** uma ocorrência pode ficar dividida entre dois blocos em `search_plain_text`. O arquivo deixa de aparecer mesmo com zero erros, `cancelled = false` e `truncated = false`. Uma linha excepcionalmente longa também pode sofrer um corte forçado. Esse comportamento merece um teste de regressão se o leitor for corrigido.

Para reproduzir pela [API Rust](../PROMPT-IA.pt-BR.md#81-teste-mínimo-pela-api-rust), use uma pasta temporária vazia com um único `texto.txt`. Faça uma execução por posição:

1. Gere 32.178.176 bytes ASCII repetindo 127 letras `x` e um `\n` por linha. Use deslocamentos em bytes a partir de zero.
2. Para cada posição `p`, restaure o texto original e substitua os nove bytes do intervalo Rust `p - 5..p + 4` por `ALFA\nBETA`, com uma quebra de linha real. Assim, `BETA` começa em `p`.
3. Configure `SearchRequest` com `name_query = "*.txt"`, `contents_mode = RegularExpression`, padrão Rust `r"ALFA\nBETA"`, `content_encoding = Utf8`, `match_case = true` e `content_workers = 1`. Compare `CompiledSearchQuery::matches_content` no texto integral e `FileSearchService::search` no diretório.

| Posição de `BETA` | Texto integral | Arquivos encontrados na busca |
| ---: | --- | ---: |
| 31.981.568 | Correspondência | 1 |
| 32.047.104 | Correspondência | **0** |
| 32.112.640 | Correspondência | 1 |

O corte observado é o primeiro múltiplo de 65.536 bytes que alcança o limiar de 32 milhões de caracteres neste texto ASCII. Outras codificações e quebras de linha podem deslocá-lo. O resultado esperado é **um arquivo nos três casos**. Até a correção, confira buscas multilinha críticas nesses arquivos com uma leitura integral quando houver memória disponível.
