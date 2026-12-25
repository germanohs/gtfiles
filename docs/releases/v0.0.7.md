# GT Files 0.0.7

Linux x86-64 · 12 de dezembro de 2026 · base Git v0.0.6

## Para usar

Extraia o pacote Linux em uma pasta separada e abra o executável GTFiles. Esta compilação usa as instruções nativas do i9-14900HX. Para outro processador, compile os fontes no computador de destino com `GT_NO_BUMP=1 cargo build --release --locked`.

Para pesquisar fontes ABL, use **Pesquisa avançada**, deixe a codificação em **Auto (UTF-8 → ISO-8859-1)** e ative **Subpastas**. A opção **Índice local (texto literal)** cria um cache privado no Linux para buscas repetidas. Consulte o manual para limites e remoção do cache.

## Mudanças

- Navegação relativa à pasta visível e recuperação do histórico após erro de leitura. Ordenação inicial e preparação de resultados em segundo plano. Prévia de diretórios grandes, cache limitado a oito listas pequenas e memória de rolagem para 64 caminhos.
- O Linux acompanha a pasta aberta com inotify e atualiza a lista quando detecta alterações. A verificação ocorre no ciclo de dois segundos da interface, fora de renomeações e operações em curso.
- Pesquisa por extensão com caminho rápido para ASCII. Pré-filtro AVX2 de duas posições com verificação final. As plataformas sem AVX2 contam com o caminho anterior.
- Lotes independentes por scanner, dimensionados de acordo com a fila. Novos trabalhos ajustam o orçamento de threads conforme as operações simultâneas. O limite de prévias é de 384 MiB, além do limite de um milhão de resultados.
- Busca booleana com Aho-Corasick para OR de pelo menos três literais, sensível à caixa e sem palavra inteira. Expressões regulares compatíveis com processamento por linha usam blocos em arquivos UTF-8 a partir de 1 MiB. As demais mantêm a leitura convencional.
- Índice invertido opcional de trigramas, validado pelos metadados em cada busca. Segmentos adicionais para alterações, verificação por CRC e publicação por renomeação.
- Correção da escolha dos workers em cópias só de arquivos grandes no Btrfs. Alocação sob demanda do buffer de cópia. Quando os métodos nativos recusam a operação, um único arquivo denso com pelo menos 256 MiB restantes pode usar dois intervalos paralelos.
- Tratamento de falhas na criação de leitores, inventário incompleto, erros de listagem e notificações de busca parcial.
- Atualização de memchr, rawzip, serde e serde_json. Inclusão direta de aho-corasick, regex-syntax, crc32fast e inotify no Linux.

## Verificação e limites

Foram executados 74 testes ativos e 143 medições comparativas. A busca foi verificada pelos resultados e prévias e a cópia com SHA-256. A interface foi compilada, sem teste gráfico interativo. A versão Windows e a transferência física entre dois SSDs não foram validadas. O ambiente recusou a criação da fila io_uring com EPERM. O executável continua usando os métodos de E/S existentes do kernel. A adaptação de threads considera a concorrência e o tamanho da fila. Não há ajuste contínuo por temperatura, latência de dispositivo ou pressão de memória.

O índice é opcional e contém informações derivadas do conteúdo. Para evitar gravação de cache, mantenha a opção desmarcada. O inotify atualiza a pasta visível. O índice de subpastas é atualizado durante a busca seguinte.
