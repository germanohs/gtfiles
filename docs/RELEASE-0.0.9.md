# GT Files 0.0.9

## Enviar para outros programas

- No Linux, selecione os itens e use o botão ao lado de Copiar ou `Ctrl+Shift+D`. Arraste o grupo da janela compacta do ripdrag para o destino. O GT Files mantém a área de transferência intacta ao abrir essa janela.
- Use `Ctrl+C` e `Ctrl+V` em programas que aceitam arquivos. Para enviar apenas os caminhos como texto, use `Ctrl+Shift+C`.
- Nos resultados da pesquisa, clique com o botão direito no nome do arquivo para copiar o arquivo, copiar o caminho ou iniciar o arraste.
- Os atalhos de arquivo respeitam o foco dos campos de texto. O arraste entre pastas e os modificadores Ctrl e Shift permanecem iguais.

## Compatibilidade

A colagem no Linux aceita listas de arquivos mesmo sem texto simples. Uma cópia externa dos mesmos caminhos de um recorte anterior passa a ser tratada como cópia. O GT Files evita executar um recorte antigo se a leitura da área de transferência do sistema falhar.

A janela compacta usa ripdrag com suporte a `--all-compact` e `--no-click`. Na ausência do ripdrag, o programa procura dragon-drop ou dragon. O destino decide se aceita arquivos, texto ou ambos. No Windows o arraste direto continua disponível na lista do explorador.

## Dependências

Conferência de 12/12/2026, com o índice local do Cargo. Das 31 dependências diretas, incluindo testes e alvos específicos, 23 coincidem com a versão estável mais alta encontrada. A tabela indica as demais. A disponibilidade online e a compatibilidade de cada migração não foram confirmadas. Esta versão conserva as dependências da 0.0.8.

| Biblioteca | Cargo.lock | Maior estável no índice local |
|---|---|---|
| crc32fast | 1.5.5 | 1.5.6 |
| eframe | 0.37.0 | 0.38.0 |
| jiff | 1.0.1 | 1.1.1 |
| sha2 (testes) | 0.11.1 | 0.11.3 |
| tikv-jemallocator | 0.7.0 | 0.8.0 |
| wgpu | 30.0.2 | 31.0.1 |
| windows | 0.62.2 | 0.101.0 |
| windows-sys | 0.61.2 | 0.101.0 |

A simulação `cargo update --offline --dry-run` propôs 25 atualizações e duas inclusões, contando dependências indiretas. Ela mantém as restrições de versão do projeto e considera os pacotes disponíveis localmente.
