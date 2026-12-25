# GT Files · Como distribuir a cópia entre threads

**19 de dezembro de 2026 · Linux · versão de trabalho 0.0.16**

O melhor resultado apareceu quando poucos arquivos de 15 ou 14 MiB ficavam no fim do inventário. Com o perfil padrão e dois SSDs, antecipá-los reduziu a mediana do tempo em **17,2% e 11,7%** nos dois lotes. Na repetição, as reduções foram de **20,8% e 8,2%**. Arquivos uniformes e cópias com clonagem de blocos tiveram resultados próximos aos anteriores.

[Dados de 590 pares de cópias](fila-copia-2026-12-19.csv) · [Fila de arquivos](../../../src/app/file_operations/copy_schedule.rs) · [Teste de desempenho](../../../tests/bench_release.rs)

## Como a fila funciona

Multiplicar o número de arquivos pela média aritmética dos tamanhos dá exatamente o total de bytes. O inventário já fornece esses tamanhos. Ponderar a própria média pelo tamanho daria um peso excessivo aos maiores arquivos na estimativa de bytes. O GT Files usa dois cálculos separados para decidir quantos arquivos pode copiar em paralelo e quais devem começar primeiro.

1. **Quantidade de executores.** O valor de **Cópia: workers** é um teto. O motor revê a divisão pelos trabalhos ativos ao fim do inventário e respeita a quantidade de arquivos. No Btrfs, limita a quatro executores para origens no volume de destino e a oito se houver origem externa.
2. **Lotes locais no Linux.** Cada arquivo contribui com `min(tamanho + 32 KiB, 1 MiB)`. A soma dividida por 1 MiB, arredondada para cima, limita o número de executores. Um arquivo de vários GiB ocupa uma vaga da fila. Vários pequenos podem compartilhar uma vaga. A soma serve para dimensionar a fila e nunca altera a contagem do progresso.
3. **Processadores e pastas.** Para uma pasta de destino, o teto local é o menor entre oito e o número de processadores lógicos disponíveis. Várias threads disputam a criação de arquivos na mesma pasta. Para várias pastas, o teto é de dois executores por processador lógico para aproveitar esperas de E/S. O sistema operacional distribui as threads pelos núcleos.
4. **Ordem.** A carga estimada é a soma dos tamanhos mais 32 KiB por arquivo. Um arquivo ganha prioridade se seu tamanho alcança um oitavo da carga média por executor, com o limiar limitado ao intervalo de 1 a 16 MiB. Esses arquivos começam do maior para o menor. Os demais conservam a ordem por pasta no Btrfs. Nos outros sistemas a fila alterna pastas de destino. A ordenação é estável e só movimenta referências ao inventário.
5. **Distribuição.** Cada executor livre pega um arquivo de cada vez. Se uma transferência demora, os demais continuam atendendo a fila. Um arquivo isolado continua usando o copiador nativo. Na versão medida aqui, se os métodos nativos do Linux recusassem um intervalo de pelo menos 256 MiB, o copiador podia dividi-lo em dois. O [teste seguinte](io-2026-12-19.md) substituiu as duplas de blocos por uma fila limitada de leitura e gravação.

Os passos 2 e 3 valem para origens em um único volume e sistemas locais reconhecidos no Linux (Btrfs, ext, F2FS, tmpfs e XFS). A cópia dentro do mesmo volume Btrfs conserva a regra específica de até quatro executores. Em rede e em sistemas desconhecidos, o motor evita reduzir a concorrência com base em suposições sobre a latência local.

Numa seleção mista com destino Btrfs, o cálculo de prioridade considera os bytes que precisam cruzar volumes. Quando todas as origens estão no volume de destino, o motor conserva a prioridade por tamanho porque a clonagem pode falhar, inclusive em diretórios com `chattr +C`.

**Exemplo.** Com oito executores, 2.048 arquivos de 4 KiB e três de 15 MiB somam 53 MiB. A estimativa com o custo por arquivo é de aproximadamente 117 MiB. O limiar de prioridade fica em 1,83 MiB. Três executores podem começar os arquivos de 15 MiB enquanto os demais iniciam os pequenos. Antes, todos os arquivos desse lote ficavam abaixo do limiar fixo de 16 MiB.

Os 32 KiB aproximam o custo de abrir, criar e finalizar um arquivo. O limite de 1 MiB por vaga reduz a criação de threads para trabalhos muito curtos. Esses valores são heurísticas baseadas nos testes locais. Arquivos esparsos, compressão e clonagem podem mudar bastante o custo físico.

## Resultados no perfil padrão

Medianas em milissegundos, 32 leitores, limite de oito executores e todos os processadores disponíveis. Cada uma das duas versões copiou os mesmos arquivos em ordem alternada. A primeira série usou 15 pares. A repetição usou 25 pares por caso e 41 no lote embaralhado.

| Origem Btrfs → outro SSD ext4 | Antes | Fila nova | Variação | Repetição, antes → depois | Pares mais rápidos na repetição |
|---|---:|---:|---:|---:|---:|
| 2.048 × 4 KiB, depois 3 × 15 MiB | 16,413 | 13,593 | −17,2% | 14,982 → 11,872 | 24/25 |
| 128 × 256 KiB, depois 5 × 14 MiB | 11,532 | 10,183 | −11,7% | 6,416 → 5,893 | 23/25 |
| 1.025 arquivos embaralhados | 16,027 | 18,428 | +15,0% | 25,074 → 24,764 | 25/41 |

A ordem dos arquivos importa. O lote embaralhado ficou mais lento na primeira série e praticamente empatado na repetição (−1,2%). Mesmo na primeira série, a fila nova terminou antes em 8 dos 15 pares. As medianas separadas das duas versões foram sensíveis às grandes diferenças de duração entre rodadas. Não há evidência de ganho consistente nesse cenário.

## Mesmo conjunto de processadores

Oito leitores, limite de oito executores e 15 pares por caso. As duas versões usaram os processadores lógicos 0, 2, 4, 6, 8, 10, 12 e 14. A coluna de executores mostra quantos arquivos o motor novo permite copiar ao mesmo tempo.

| Lote | Destino | Executores | Antes (ms) | Depois (ms) | Variação |
|---|---|---:|---:|---:|---:|
| 8 × 4 KiB | ext4 | 1 | 0,686 | 0,566 | −17,5% |
| 8 × 128 KiB | ext4 | 2 | 0,736 | 0,611 | −17,0% |
| 192 × 4 KiB | ext4 | 7 | 1,416 | 1,346 | −4,9% |
| 7 × 4 KiB e 1 × 64 MiB | ext4 | 2 | 12,333 | 12,357 | +0,2% |
| 2.048 pequenos e 3 × 15 MiB | ext4 | 8 | 14,631 | 11,673 | −20,2% |
| 128 pequenos e 5 × 14 MiB | ext4 | 8 | 5,883 | 4,937 | −16,1% |
| 1.025 embaralhados | ext4 | 8 | 14,303 | 13,944 | −2,5% |
| 64 × 4 MiB | ext4 | 8 | 11,645 | 11,640 | ≈ 0% |
| 6 arquivos de 32 a 96 MiB | ext4 | 6 | 22,017 | 22,262 | +1,1% |
| 16.384 × 1 KiB em 64 pastas | ext4 | 8 | 49,011 | 46,606 | −4,9% |
| 2.048 pequenos e 3 × 15 MiB | Btrfs | 4 | 19,865 | 19,809 | −0,3% |
| 128 pequenos e 5 × 14 MiB | Btrfs | 4 | 1,480 | 1,472 | −0,5% |
| 16.384 × 1 KiB em 64 pastas | Btrfs | 4 | 173,470 | 174,615 | +0,7% |
| 2.048 pequenos e 3 × 15 MiB | Btrfs sem clonagem | 4 | 20,504 | 19,419 | −5,3% |
| 128 pequenos e 5 × 14 MiB | Btrfs sem clonagem | 4 | 6,850 | 5,824 | −15,0% |

Com oito arquivos de 4 KiB, a economia absoluta foi de 0,120 ms. A mediana do pico de memória residente do processo caiu de 10.456 para 4.900 KiB. Nos 16.384 arquivos entre SSDs, passou de 21.476 para 18.672 KiB. O pico inclui o executável de teste, a varredura, o inventário e os buffers.

## Quantos executores usar

Na série com quatro processadores disponíveis e limite de 16, a fila usou quatro executores para os dois lotes com arquivos médios no fim. As medianas caíram 12,2% e 12,0%. Com 64 pastas, a fila usou oito. Nesse caso a mediana subiu 2,7% e o pico de memória caiu de 29.912 para 19.032 KiB.

A série com todos os processadores e limites de 1, 2, 4, 8, 16 e 32 tem 11 pares por configuração. Com limite de 32 e apenas uma pasta, a fila escolheu oito executores. Para o lote com três arquivos de 15 MiB no fim, o tempo caiu de 24,220 para 20,460 ms. Para os cinco de 14 MiB, de 12,038 para 7,852 ms. Ao limitar a um executor, a fila conserva a ordem do inventário e não há distribuição para otimizar.

## Método e reprodução

- Core i9-14900HX com 32 processadores lógicos, Linux 7.3.9 x86-64 e Rust 1.100.1. Dois SSDs NVMe distintos, com origem em Btrfs e destino em ext4 ou no próprio Btrfs. Para `nocow`, o teste marcou apenas um diretório temporário vazio com `chattr +C`. Uma tentativa de clonagem nesse diretório confirmou a recusa de `FICLONE`.
- A referência `baseline` usa o motor anterior, igual ao de `9be3cc5`, com as demais alterações locais da 0.0.16 preservadas. A revisão `balanced` usa a fila ponderada. As duas compilações usaram o mesmo perfil otimizado sem interface e os mesmos parâmetros do teste. A referência também recebeu os parâmetros configuráveis de leitura e cópia do teste. A coluna `copy_workers` fica vazia na referência, que ainda não publicava esse número.
- Uma execução de aquecimento por versão, lote e configuração verificou os arquivos por SHA-256 fora do cronômetro. Nas rodadas seguintes foram conferidos totais de itens, diretórios e bytes, ausência de erros, cancelamento e bytes pendentes. Cada chamada usou um novo diretório temporário. A série alternou a ordem das duas versões a cada par. Cada tempo inclui inventário, preparação, transferência e publicação dos arquivos. Exclui a remoção da cópia e o custo de abrir o processo de teste.
- O CSV reúne as séries comparativas da revisão. `default` e `repeat` usam os padrões 32/8. `controlled` usa 8/8 e oito processadores lógicos. `four_cpus` usa 4/16 e os processadores 0, 2, 4 e 6. `limits` usa 32 leitores e varia o teto de executores em ordem embaralhada. O campo `workers` é o teto solicitado. `items` inclui a pasta de origem. `maxrss_kib` é o pico do processo medido por GNU time.
- O cache do sistema estava aquecido. O motor não força `fsync` ao final da cópia. Os tempos medem a conclusão informada pelo aplicativo. Não medem a persistência física de todos os blocos. Os resultados são locais e podem variar com o sistema de arquivos, a carga e a ordem da varredura.

Os lotes foram gerados com Python e `random.Random(16).randbytes`, reiniciando o gerador a cada lote e gravando em blocos de até 1 MiB. Nomes sequenciais de `f000000.bin` em diante. O lote `tiny` tem 64 pastas com 256 arquivos cada. Os demais usam uma pasta.

| Código no CSV | Conteúdo |
|---|---|
| `sm8`, `sm192` | 8 ou 192 arquivos de 4 KiB |
| `m8` | 8 arquivos de 128 KiB |
| `dominant` | 7 arquivos de 4 KiB e um de 64 MiB |
| `tail` | 2.048 arquivos de 4 KiB seguidos de 3 de 15 MiB |
| `medium` | 128 arquivos de 256 KiB seguidos de 5 de 14 MiB |
| `mixed` | 800 × 4 KiB, 120 × 128 KiB, 60 × 1 MiB, 32 × 2 MiB, 10 × 7 MiB e 3 × 15 MiB, embaralhados com `random.Random(15).shuffle` |
| `equal` | 64 arquivos de 4 MiB |
| `large` | 32, 64, 32, 48, 96 e 40 MiB, nessa ordem |
| `tiny` | 16.384 arquivos de 1 KiB |

Para testar outra pasta, indique uma origem somente para leitura e uma pasta de trabalho existente fora dela. Use um diretório de compilação separado para preservar o executável instalado e o número da versão.

```bash
export GT_BENCH_SRC="/caminho/para/origem"
export GT_BENCH_WORK="/caminho/para/pasta-de-trabalho"
export GT_CASE=copy GT_BENCH_SCANNERS=32 GT_BENCH_WORKERS=8
export GT_NO_BUMP=1 CARGO_TARGET_DIR="$PWD/target/bench-fila"
GT_VERIFY=1 cargo test --locked --release --no-default-features \
    --test bench_release -- --ignored --nocapture --exact release_comparison
```

A saída `RESULT copy` traz tempo em milissegundos, itens e bytes. `COPY_WORKERS` informa quantos executores foram escolhidos para os arquivos. Para repetir as medições de tempo e de memória após validar o conteúdo, retire `GT_VERIFY=1`. O teste remove apenas o diretório temporário que criou para a rodada.

## Segundo ensaio · núcleos de desempenho no Linux

[Dados dos 436 pares adicionais](afinidade-copia-2026-12-19.csv)

A comparação acima mede a revisão da fila antes de estender a preferência por núcleos de desempenho. Neste segundo ensaio, o GT Files manteve essa fila e alterou a afinidade apenas dos executores de cópia. A máquina de teste tem 32 processadores lógicos. O Linux identificou os de 0 a 15 como pertencentes aos núcleos de desempenho.

Nas cópias entre sistemas de arquivos locais reconhecidos com todas as origens em um único volume, a nova regra pede esses núcleos quando a soma dos tamanhos chega a 32 MiB e há mais de um executor. Esse limiar é uma escolha de implementação para evitar a consulta de topologia em lotes curtos. As cópias internas do Btrfs conservam a regra de 4.096 arquivos. A máscara de CPUs permitida pelo sistema sempre prevalece. Se a interseção tiver menos processadores do que executores, a afinidade original continua em vigor. Para desativar a preferência, inicie o aplicativo com `GT_DISABLE_COPY_AFFINITY=1 ./GTFiles`.

### Comparação com o mesmo executável

A série `validated` alternou a variável `GT_DISABLE_COPY_AFFINITY=1` (`off`) e a ausência dela (`on`). Usamos os mesmos dois SSDs, 32 leitores e 15 pares por combinação. No lote `mixed`, repetimos o embaralhamento com as sementes 15, 43 e 97, mantendo os mesmos tamanhos e a mesma quantidade de arquivos. O aquecimento conferiu os conteúdos por SHA-256. Os tempos abaixo são medianas em milissegundos.

| Lote | Executores | Sem preferência | Com preferência | Variação |
|---|---:|---:|---:|---:|
| Embaralhado 15 | 4 | 19,966 | 20,851 | +4,4% |
| Embaralhado 43 | 4 | 37,785 | 22,448 | −40,6% |
| Embaralhado 97 | 4 | 37,789 | 23,285 | −38,4% |
| Embaralhado 15 | 8 | 14,564 | 14,781 | +1,5% |
| Embaralhado 43 | 8 | 16,705 | 17,089 | +2,3% |
| Embaralhado 97 | 8 | 16,086 | 15,782 | −1,9% |
| 2.048 pequenos e 3 × 15 MiB | 4 | 13,697 | 13,803 | +0,8% |
| 2.048 pequenos e 3 × 15 MiB | 8 | 13,242 | 12,713 | −4,0% |
| 128 pequenos e 5 × 14 MiB | 4 | 7,590 | 7,653 | +0,8% |
| 128 pequenos e 5 × 14 MiB | 8 | 6,495 | 6,375 | −1,8% |

Com quatro executores, o benefício variou bastante conforme a rodada e a ordem. Com oito, a mediana dos 45 pares embaralhados passou de 15,864 para 15,428 ms, mas o percentil 90 subiu de 17,989 para 19,061 ms. O perfil padrão de oito executores continua sendo a recomendação para esta máquina. A preferência pode reduzir o tempo quando o sistema atribuiria o trabalho a núcleos mais lentos. Não há garantia de melhoria em todo lote ou em outra máquina.

### Ensaios exploratórios

As séries `probe`, `repeated` e `four` compararam o motor com a fila ponderada (`current`) e o protótipo da preferência (`prefer`), com 13, 21 e 9 pares por combinação. A série `repeated` inverteu a ordem inicial dos executáveis.

A série `depth` manteve ambos os processos nos mesmos oito processadores lógicos do ensaio controlado e comparou o limiar normal de 1/8 com 1/64 da carga por executor (`deeper`). Antecipar mais arquivos elevou o tempo em 44 dos 45 pares. As medianas pioraram entre 12,4% e 13,2%. O limiar permaneceu em 1/8.
