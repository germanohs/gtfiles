# GT Files 0.0.8 — Rolagem dos resultados

Para testar, extraia o pacote Linux em uma pasta separada e abra o GTFiles dessa pasta. Em Pesquisa, use `*.*`, conteúdo `no-undo`, modo literal, subpastas ativas e a codificação padrão com fallback para Windows-1252. A melhoria da rolagem funciona com o índice local desligado.

## Mudança

A versão 0.0.7 usava uma lista virtual, mas copiava caminhos, textos e destaques e reordenava todos os arquivos a cada quadro antes de desenhar o trecho visível. O FindTextInFilesRust mantém uma lista de posições para os cabeçalhos e as linhas. A versão 0.0.8 do GT Files guarda somente a posição inicial e o índice de cada arquivo. A ordem por caminho é preparada uma vez em segundo plano. Uma busca binária localiza o primeiro arquivo visível e o painel lê as linhas seguintes diretamente nas prévias existentes.

Os cabeçalhos, ocorrências e separadores ocupam 24 pontos cada. Os caminhos longos continuam em uma linha com rolagem horizontal. Ao iniciar outra pesquisa, a rolagem começa no topo. Permanecem o duplo clique, o menu de contexto, a cópia de caminho e a exportação.

## Medição em 12 de dezembro de 2026

A mesma busca em Fontes, em modo de leitura, examinou 123.901 arquivos e encontrou 94.766 arquivos com 1.997.187 linhas correspondentes. A lista contém 2.096.797 posições, incluindo cabeçalhos, separadores e prévias limitadas por arquivo. A tabela auxiliar ocupa aproximadamente 1,45 MiB em x86-64, além dos resultados originais.

| Processamento da lista por quadro | Anterior | Novo |
|---|---:|---:|
| Mediana | 457,58 ms | 0,32 ms |
| Mínimo | 439,66 ms | 0,24 ms |
| Máximo | 468,97 ms | 0,70 ms |

Comparação dos dois caminhos de desenho na mesma compilação Release, com os mesmos resultados em memória. O teste usou egui em modo sem janela, tema escuro, área de 1.500 × 480 pontos e deslocamentos variados. Foram descartados dois quadros de aquecimento e medidos dez por implementação. A medição inclui a criação dos elementos visuais e a conversão em malhas na CPU. Não inclui busca, criação inicial da tabela de posições, demais painéis, GPU nem apresentação no monitor. Não equivale a uma taxa de FPS. Os tempos foram medidos antes do ajuste final do rótulo de singular.

Para repetir a medição da nova lista, informe a pasta em GT_BENCH_SRC e execute `GT_NO_BUMP=1 cargo test --locked --release --lib bench_list -- --ignored --nocapture`. Para compilar o aplicativo preservando a versão, use `GT_NO_BUMP=1 cargo build --release --locked`.
