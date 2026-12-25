# GT Files · Revisão de estrutura e desempenho em 20/12/2026

A [revisão seguinte](copia-desfazer-2026-12-20.md) trata as leituras pendentes em Propriedades e Desfazer e repete as medições de cópia em memória e entre dois SSDs.

O ganho mais consistente apareceu na **primeira busca com criação do índice**. Com a afinidade de CPU fixa, a revisão terminou antes da base em 19 dos 20 pares. O tempo mediano caiu 7,0%. A cópia levou 2,1% a mais nessa série e 1,0% a menos na série sem afinidade. O teste de cópia não indica uma mudança consistente de velocidade.

[216 pares de medições em CSV](refatoracao-2026-12-20.csv) · [Código do teste](../../../tests/bench_release.rs)

## Comparação

Base em `c0e78335` e revisão local do GT Files 0.0.16. A comparação inclui as mudanças anteriores à divisão dos módulos. Ela mede o conjunto das alterações no motor. A última rodada de ajustes na navegação e na interface ficou fora da medição.

| Cenário | Base, ms | Revisão, ms | Variação | Variação sem afinidade |
|---|---:|---:|---:|---:|
| Busca literal | 20,09 | 20,04 | −0,3% | +5,1% |
| Texto ausente | 17,98 | 17,73 | −1,4% | −0,2% |
| Expressão regular | 24,02 | 24,04 | +0,1% | −3,8% |
| Cópia | 59,05 | 60,29 | +2,1% | −1,0% |
| Busca literal com criação do índice | 75,84 | 70,57 | −7,0% | −8,7% |
| Busca literal com índice existente | 11,94 | 11,82 | −1,1% | +11,1% |

As três primeiras colunas numéricas usam afinidade fixa. A variação compara as medianas antes do arredondamento. Valores negativos indicam menos tempo. A inversão do resultado em alguns cenários recomenda cautela ao extrapolar diferenças pequenas.

## Método

- Linux, Intel Core i9-14900HX, Rust 1.100.1. Dados, índices e cópias em `tmpfs`. A medição exclui a sincronização com armazenamento físico. Não há medida de vazão de SSD, HD ou rede.
- Cada versão foi compilada em release com `GT_NO_BUMP=1 cargo test --locked --release --no-default-features --test bench_release --no-run`. Cada amostra executou o binário com `--ignored --exact release_comparison --nocapture`.
- Um par de aquecimento descartado por cenário, depois 16 pares com o escalonador livre e, em nova série, 20 pares com `taskset -c 0,2,4,6,8,10,12,14`. A ordem das versões alternou a cada par. A coluna `primeira_execucao` indica qual começou.
- A pasta `GT_BENCH_SRC` tinha 384 subpastas com 100 arquivos UTF-8 de extensão `.p` cada, totalizando 187.084.640 bytes. A pasta temporária `GT_BENCH_WORK` ficou fora da origem. Foram usados `GT_BENCH_SCANNERS=8`, `GT_BENCH_WORKERS=8` e `GT_VERIFY=1`.
- `GT_CASE` recebeu `literal`, `rare`, `regex` ou `copy`. As duas séries com índice usaram `literal` e `GT_INDEX=1`. Cada versão teve seu próprio `XDG_CACHE_HOME`, vazio para cada criação e reutilizado para as consultas com índice existente.
- A busca literal e a expressão regular encontraram os mesmos 7.680 arquivos e linhas nas duas versões. O texto ausente teve zero resultados. Os totais e os resumos de verificação das buscas coincidiram. O teste de cópia conferiu o SHA-256 de cada arquivo fora do intervalo cronometrado. Nenhuma execução relatou erro.

O trecho abaixo recria a massa de dados em uma pasta temporária nova.

```python
from pathlib import Path
from tempfile import mkdtemp

root = Path(mkdtemp(dir="/tmp"))
print(root)
for i in range(384):
    folder = root / f"folder-{i:03}"
    folder.mkdir()
    for j in range(100):
        marker = 'cod-estabel = "A2". no-undo' if j % 5 == 0 else "total do pedido por dia e item."
        text = f"file {i % 96}-{j}, relatório de vendas UTF-8.\n{marker}\r\n"
        text += "linha de relatório com acentuação e referência 12345678\n" * 80
        (folder / f"teste-{j:03}.p").write_bytes(text.encode())
```

## Mudanças e verificações

Cada aba passou a guardar caminho, histórico, busca e ordenação. A exportação compartilha os resultados e preserva a ordem do momento do pedido. A navegação com falha conserva o histórico, inclusive no limite de 256 entradas. A barra lateral distingue uma resposta vazia de uma lista inalterada e atende a uma nova solicitação recebida durante a atualização.

A exclusão de pastas vazias passou a usar referências aos diretórios pais. O teste reproduziu a troca de uma subpasta por um link após a varredura e confirmou que a pasta externa sobreviveu. A movimentação também revalida o destino.

- Passaram 156 testes padrão e os 11 testes normalmente ignorados, executados separadamente em ambientes temporários. O Clippy passou com `--all-targets -- -D warnings` com e sem GUI. O build de release preservou a versão e o conteúdo de `GTFiles.conf`.
- No Linux, o Xvfb permitiu conferir explorador, busca, propriedades e uma colagem por Ctrl+V com comparação dos bytes. Um KWin virtual permitiu testar a área de transferência nativa do Wayland. Os testes de integração do rclone usaram armazenamento local. Não foram feitas montagens de rede nem alterações administrativas no Samba.
- `cargo check --locked --all-targets` passou separadamente para `x86_64-pc-windows-gnu` e `aarch64-apple-darwin`. A verificação conjunta dos dois alvos reproduziu, na base e na revisão, o conflito entre as assinaturas de `eframe::App::on_exit` com e sem `glow`. A execução gráfica foi validada apenas no Linux.
- `git diff --check` e o rustfmt passaram nos arquivos Rust alterados e novos. O `cargo fmt --all -- --check` ainda aponta dez arquivos sem alterações que já divergiam na base, incluindo quatro do kit Fluent.

## Standards

1. **Regra documentada, atendimento parcial.** [Trabalho em segundo plano](../../../src/fluent/RECEITAS.md#trabalho-em-segundo-plano) pede que operações demoradas saiam da interface. Samba, abertura com outro aplicativo, cor do sistema, exportação e leitura da área de transferência no Linux passaram para tarefas em segundo plano. A leitura inicial de metadados em [Propriedades](../../../src/gui/properties.rs), a resolução de links e o inventário para [desfazer](../../../src/gui/undo.rs) ainda podem causar pausas em volumes lentos.
2. **Responsabilidades concentradas, avaliação de manutenção.** O controlador misturava navegação, tarefas, eventos e unidades. Essas funções agora têm [módulos separados](../../../src/app/controller/). A interface, as operações de arquivo e o leitor de conteúdo também foram divididos.
3. **Duplicação, avaliação de manutenção.** Controles visuais, validação de nomes, contagem de linhas, consulta ao PATH, execução via pkexec e tipos de armazenamento passaram a usar implementações compartilhadas.

## Spec

1. **Limpeza e compatibilidade.** As preferências antigas de paralelismo continuam legíveis e deixam de ser gravadas. A remoção de reexportações de [lib.rs](../../../src/lib.rs) exige atualizar importações de consumidores externos para `gt_files::app`, `gt_files::core` ou `gt_files::platform`. O estado da aba ativa passou a ser acessado por `active_tab()` e `active_tab_mut()`. O leitor passou a distinguir `ContentReadError::BinaryFile` e `InvalidEncoding` diretamente.
2. **Fluidez.** A interface passou a reutilizar cálculos de seleção e formatação e a receber respostas por canais. As animações indeterminadas do kit Fluent ainda solicitam redesenho contínuo.
3. **Busca e cópia.** Os filtros de data preparam limites antes da varredura. O índice Linux agrupa até 128 atualizações e encaminha conteúdo já lido à busca literal. As verificações de identidade foram preservadas. No teste isolado de oito trechos de 32 MiB mais 13 bytes, o reaproveitamento dos buffers do Linux reduziu de 24 para 3 as alocações de 1 MiB. A tabela acima mostra o tempo de cópia medido separadamente.
4. **Correção dos resultados.** O limite de prévias vale para o arquivo completo na busca por expressão regular. As regressões cobrem contagem booleana após o limite, posições em Unicode e palavras na fronteira de blocos.

**Resumo da revisão** — Standards teve três achados, com maior risco nas leituras síncronas em volumes lentos. Spec teve quatro, com maior impacto na compatibilidade da API Rust.
