# Bibliotecas e dependências

[Instruções para agentes](../../AGENTS.md) · [Versões em 02/01/2027](VERSOES-2027-01-02.md) · [Validação](VALIDACAO.md)

O [Cargo.toml](../../Cargo.toml) declara faixas de versão, features e alvos. O [Cargo.lock](../../Cargo.lock) registra a resolução. `cargo tree` mostra quais pacotes entram na compilação selecionada. Para responder “qual versão usamos?”, confira a árvore com as mesmas features e a mesma plataforma do executável.

## Catálogo de dependências diretas

| Área | Bibliotecas | Função no GT Files |
| --- | --- | --- |
| Interface | `kit-rune`, `wl-clipboard-rs` | [Kit local](../../vendor/kit-rune/src/lib.rs), janela, controles e [área de transferência Wayland](../../src/gui/desktop/linux/clipboard.rs). Ambas são opcionais e ativadas pela feature padrão `gui`. |
| Trabalho paralelo | `rayon`, `crossbeam-channel` | Paralelismo de dados em [modelos](../../src/core/models.rs) e filas limitadas de [pesquisa](../../src/app/search_service/run.rs) e [cópia](../../src/app/file_operations/small_pipeline.rs). Para mensagens da janela, o controlador já usa `std::sync::mpsc`. |
| Busca literal e múltiplos termos | `memchr`, `aho-corasick` | [Varredura de linhas](../../src/app/find_text_worker/lines.rs) e [alternativas de termos simples](../../src/core/search_query.rs). A validação final preserva a semântica da consulta. |
| Expressões regulares | `regex`, `regex-syntax` | [Compilação](../../src/core/search_query.rs) e [análise do padrão](../../src/app/regex_stream.rs) para decidir quando é seguro processar linha por linha. |
| Codificações | `encoding_rs`, `simdutf8` | [Decodificação](../../src/app/content_reader/encoding.rs) e [validação UTF-8](../../src/app/content_reader/plain.rs). Teste caracteres partidos entre blocos e modos legados. |
| Documentos Office | `rawzip`, `flate2`, `quick-xml` | [Pacotes ZIP e Deflate](../../src/app/content_reader/documents/package.rs) e [leitura de XML](../../src/app/content_reader/documents/xml.rs). `flate2` usa `zlib-rs` e `runtime_detection`. |
| Sistema e memória | `libc`, `memmap2`, `inotify`, `tikv-jemallocator` | [Operações Linux](../../src/platform/linux/copier.rs), [mapeamento](../../src/platform/unix_fs_ops.rs), [mudanças de diretório](../../src/app/directory.rs) e [alocador global](../../src/main.rs). A [configuração do Cargo](../../.cargo/config.toml) define parâmetros do jemalloc. |
| Preferências e integrações | `serde`, `serde_json`, `percent-encoding` | [Preferências](../../src/core/settings.rs), [dados de unidades](../../src/platform/linux/storage_parsers.rs) e [URIs de rede](../../src/core/network_models/uri.rs). Preserve a compatibilidade de leitura e a codificação correta de caminhos. |
| Histórico | `rusqlite`, `sha2` | [SQLite incorporado](../../src/app/history/store.rs) com `bundled` e `fallible_uint`. O [nome do banco](../../src/app/history.rs) deriva do caminho do perfil via SHA-256. `sha2` também aparece em testes. |
| Datas e erros | `jiff`, `thiserror` | [Datas e fusos horários](../../src/core/search_query/dates.rs), [horário das operações](../../src/app/controller/operations.rs) e [erros tipados](../../src/app/content_reader.rs). |
| Temporários e identificadores | `tempfile`, `uuid` | [Arquivos temporários de cópia](../../src/platform/linux/copier/pipeline.rs), [nomes únicos](../../src/platform/linux/copier/entries.rs) e dados descartáveis de teste. Criação exclusiva e permissões continuam necessárias. |

## Como conferir sem atualizar

Execute na raiz. Os três primeiros comandos usam a resolução travada. A simulação final consulta os registros remotos e pode atualizar o cache do Cargo. Ela preserva o arquivo de versões do projeto.

```bash
GT_NO_BUMP=1 cargo tree --locked --target x86_64-unknown-linux-gnu --depth 1 -e normal
GT_NO_BUMP=1 cargo tree --locked --target x86_64-unknown-linux-gnu -e normal,build -d
GT_NO_BUMP=1 cargo tree --locked -e features -i flate2
GT_NO_BUMP=1 cargo update --dry-run -v
```

- Se houver mais de uma versão de uma crate, consulte `cargo tree --locked -i nome@versão` para cada uma. Exemplo desta árvore: `quick-xml@0.42.0` é direta; `quick-xml@0.41.0` entra pelo `wayland-scanner`.
- Compare também com a maior versão estável disponível no [registro do Cargo](https://crates.io/), excluindo pré-lançamentos e versões retiradas. A simulação obedece às faixas do manifesto, ao compilador e às demais dependências.
- Para repetir a seleção sem interface, acrescente `--no-default-features` ao `cargo tree`. Use `--offline` quando todos os pacotes já estiverem disponíveis localmente. Para verificar novidades, consulte o registro online.

## Como decidir uma mudança

1. Verifique se `std` ou uma biblioteca da tabela já resolve a tarefa. Para uma dependência nova, explique finalidade, licença, manutenção, tamanho, requisitos nativos, compatibilidade com Rust e custo de compilação.
2. Mantenha as dependências Linux na seção do alvo. Para um recurso exclusivo da interface, use uma dependência opcional associada a `gui`. Para uso exclusivo em testes, prefira `dev-dependencies`.
3. Em atualização autorizada, trate uma família de cada vez. Para uma versão permitida, use a atualização direcionada do Cargo (`cargo update -p nome@versão-atual`). Fora da faixa, revise as mudanças de API e ajuste o manifesto deliberadamente. Deixe o Cargo gerar o lockfile e confira todas as mudanças transitivas.
4. **Rune:** as duas entradas `rune` e `rune-kit` no [manifesto do kit](../../vendor/kit-rune/Cargo.toml) devem apontar para a mesma revisão. Confira features como `native-file-dialog`, rode a [galeria](../../vendor/kit-rune/examples/galeria/main.rs) em ambiente de teste e verifique seletor de arquivos, menus, listas e foco no Wayland. A ponta de desenvolvimento não é uma publicação estável.
5. Rode a [validação](VALIDACAO.md) com e sem interface. Para uma biblioteca no caminho de leitura, cópia ou renderização, compare resultado, tempo e memória. Revise avisos de segurança separadamente da comparação de versões.

## Programas do sistema

Estes recursos dependem da instalação Linux. Confira a disponibilidade da ferramenta, a sessão gráfica e o serviço antes de diagnosticar falha em Rust.

| Recurso | Dependência ou alternativa | Ponto de entrada |
| --- | --- | --- |
| Pesquisa em PDF | Poppler, comando `pdftotext` | [Extração](../../src/platform/tools.rs) |
| Compactar e extrair | 7-Zip: `7z`, `7zz` ou `7za` | [Compactação](../../src/app/archive.rs) |
| Montar discos e volumes criptografados | `udisks2`, `util-linux` e agente Polkit | [Armazenamento](../../src/platform/linux/storage.rs) |
| Descobrir, conectar e compartilhar | Avahi, `smbclient`, KIO-FUSE ou GVfs, `cifs-utils`, `sshfs` e Samba, conforme a ação | [Rede](../../src/platform/linux/network.rs), [compartilhamento](../../src/platform/linux/samba.rs) |
| Seletores do sistema | `kdialog` ou `zenity`, conforme o ambiente | [Requisitos do manual](../MANUAL.pt-BR.md#1-instalar-e-abrir) |

Documente a ausência de uma dependência opcional na ação afetada. Não instale pacotes, altere permissões ou inicie serviços sem autorização.
