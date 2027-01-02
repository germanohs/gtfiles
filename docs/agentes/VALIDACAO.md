# Validação, desempenho e entrega

[Instruções para agentes](../../AGENTS.md) · [Arquitetura](ARQUITETURA.md) · [Operações e dados](OPERACOES.md) · [Limites conhecidos](LIMITES.md)

## Ambiente

Execute na raiz com Linux, Rust estável, Clang e LLD. Confira `rustc -V`, `cargo -V`, `git status -sb` e [VERSION](../../VERSION). O alias `cargo rapido` vem de [`.cargo/config.toml`](../../.cargo/config.toml) e requer Cargo 1.100 ou superior e o perfil `rapido` em `~/.cargo/config.toml`. Sem o perfil local, troque `cargo rapido` por `cargo` e retire `--profile rapido` do Clippy. Nesta instalação, `cargo rapido clippy` usa `dev` se o comando omitir `--profile rapido`.

Use `GT_NO_BUMP=1` para preservar os carimbos de versão. `--locked` impede o Cargo de reescrever [Cargo.lock](../../Cargo.lock), mas não controla as gravações de [build.rs](../../build.rs). Se as dependências estiverem no cache, acrescente `--offline` antes de `--`. Não retire `--locked` para contornar uma resolução inconsistente.

## Comece pela área alterada

Escolha o filtro que exercita a mudança. Confira que o comando executou testes: um filtro digitado incorretamente pode terminar com êxito e zero casos. [integration](../../tests/integration/main.rs) é um único executável com módulos por assunto.

```bash
GT_NO_BUMP=1 cargo rapido test --locked --test integration search_equivalence::
GT_NO_BUMP=1 cargo rapido test --locked --test integration races::
GT_NO_BUMP=1 cargo rapido test --locked --lib gui::app::tests::acessibilidade::
GT_NO_BUMP=1 cargo rapido test --locked --test i18n
```

| Mudança | Filtros ou alvo | Verifique |
| --- | --- | --- |
| Navegação e seleção | `--test integration` com `controller::` ou `folders::`; `--lib` com `gui::app::tests::abas::` | Carga atrasada, falha de navegação, troca de aba e linha correta após ordenar. |
| Pesquisa | `--test integration` com `queries::`, `search::`, `find_text::`, `search_equivalence::`, `encodings::`, `documents::` ou `results::`; `--lib app::search_service::` | Mesmos arquivos, erros, prévias e destaques nos leitores aplicáveis. Diferencie limite de resultados e limite de prévia. |
| Transferências | `--test integration` com `copy::`, `transfers::`, `moves::`, `links::`, `sparse::`, `races::`, `delete::` ou `undo::` | Bytes, estrutura, metadados, troca de origem ou destino, cancelamento e ausência de remoção prematura. |
| Histórico e preferências | `--lib app::history::`, `--lib app::settings_store::`, `--test integration settings::` | Perfil antigo, leitura inválida, retenção, falha de escrita e acesso concorrente. |
| Integração Linux | `--test integration` com `permissions::`, `archives::`, `storage::`, `network::` ou `elevation::` | Entradas inválidas, falta de ferramenta e recusa de autorização. Não altere o sistema real para completar o teste. |
| Interface e idiomas | `--lib` com `gui::app::tests::foco::`, `gui::app::tests::acessibilidade::`, `gui::pages::search::` ou `gui::pages::settings::`; `--test i18n` | Foco, teclado, tamanho mínimo, diálogos, rótulos nos dois idiomas e estados de erro. |

Inclua um caso de sucesso, um de falha e, quando aplicável, interrupção em andamento. Prefira `tempfile::tempdir()` e entradas sintéticas. Um teste de dois volumes pode retornar cedo sem montagens distintas; confira se o caminho pretendido foi exercitado.

## Verificação de código

Se já vai testar, vá direto aos testes. Para uma verificação intermediária sem gerar executável, use `GT_NO_BUMP=1 cargo rapido check --locked`. Para a revisão final de código:

```bash
cargo fmt --check --package GTFiles
GT_NO_BUMP=1 cargo rapido test --locked
GT_NO_BUMP=1 cargo rapido test --locked --no-default-features
GT_NO_BUMP=1 cargo rapido clippy --profile rapido --locked --all-targets -- -D warnings
GT_NO_BUMP=1 cargo rapido clippy --profile rapido --locked --all-targets --no-default-features -- -D warnings
git diff --check
git status -sb
```

A suíte padrão inclui a interface. A segunda verifica a independência da biblioteca. Registre aprovados, falhos e ignorados por configuração. Evite executar todos os ignorados de uma vez; alguns usam a sessão gráfica, a área de transferência ou um volume grande de dados.

## Teste manual da interface

Em uma sessão Wayland de teste, use dados fictícios e diretórios privados. `GT_NO_DESKTOP_INTEGRATION` é lida **na compilação** em [gui.rs](../../src/gui.rs). O exemplo conserva `XDG_RUNTIME_DIR` da sessão para chegar ao compositor. Sem o perfil local, ajuste também `target/rapido` para `target/debug`.

```bash
(
  set -eu
  GT_NO_BUMP=1 GT_NO_DESKTOP_INTEGRATION=1 cargo rapido build --locked --bin GTFiles
  lab=$(mktemp -d)
  printf 'Perfil temporário: %s\n' "$lab"
  mkdir -p "$lab"/{config,estado,dados,cache,entrada}
  cp target/rapido/GTFiles "$lab/GTFiles"
  cd "$lab"
  HOME="$lab" XDG_CONFIG_HOME="$lab/config" XDG_STATE_HOME="$lab/estado" \
    XDG_DATA_HOME="$lab/dados" XDG_CACHE_HOME="$lab/cache" \
    "$lab/GTFiles" --config "$lab/perfil.conf" "$lab/entrada"
)
```

A cópia do executável mantém o histórico padrão do teste separado da instalação. A área de transferência e os serviços da sessão permanecem compartilhados. Confira a [lista da interface](INTERFACE.md#antes-de-entregar-a-tela), feche o programa e limpe apenas o diretório temporário criado por esse teste.

## Medições reproduzíveis

Registre revisão do código, perfil, CPU, volumes, sistema de arquivos, tamanho e distribuição dos dados, threads e estado do cache. Compare antes e depois nas mesmas condições. Distinga clonagem de cópia física e retorno da operação de escrita efetivamente sincronizada. Confira a equivalência dos resultados antes de interpretar o tempo.

O alvo [bench_release](../../tests/bench_release.rs) é um teste ignorado executado por `cargo test`. Este exemplo pequeno verifica a configuração da medição de pesquisa; ele não mede vazão representativa.

```bash
(
  set -eu
  ensaio=$(mktemp -d)
  printf 'Ensaio temporário: %s\n' "$ensaio"
  mkdir "$ensaio/entrada" "$ensaio/trabalho"
  printf 'cod-estabel = "A"\n' > "$ensaio/entrada/amostra.txt"
  GT_NO_BUMP=1 GT_BENCH_SRC="$ensaio/entrada" GT_BENCH_WORK="$ensaio/trabalho" \
    GT_CASE=literal GT_BENCH_WORKERS=2 cargo rapido test --locked --test bench_release \
    -- --ignored --exact release_comparison --nocapture
)
```

Espere um arquivo e uma linha encontrados. `GT_BENCH_WORK` deve existir e ficar fora da origem. Use pastas de teste exclusivas, remova-as ao terminar e registre medições finais no perfil de produção. Veja o [relatório de referência](../benchmark/estudos/usabilidade-desempenho-2026-12-26.md) para interpretar resultados históricos.

## Documentação e entrega

- **Só documentação:** confira cada destino relativo a partir do arquivo que contém o link, inclusive as âncoras. Valide tabelas, cercas de código, nomes de símbolos e filtros nos testes. Compare `git status --short --untracked-files=all` com o estado inicial; arquivos novos ficam fora de `git diff --check`.
- **Executável de produção local:** `GT_NO_BUMP=1 cargo build --release --locked`. Confira `target/release/GTFiles`, avisos do compilador e alterações em `VERSION`, `BUILD_DATE` e `Cargo.toml`.
- **Distribuição solicitada:** [scripts/release/build.sh](../../scripts/release/build.sh) prepara a compilação x86-64 genérica em `target/package-<versão>/linux/`. Se necessário, [sysroot.py](../../scripts/release/sysroot.py) baixa os pacotes do ambiente Debian. O script verifica o requisito de glibc. A publicação é uma ação separada.
- **Relato:** indique a mudança observável, arquivos relevantes, comandos e resultados, condições não cobertas e riscos. Nunca apresente uma simulação de atualização como teste das versões novas.
