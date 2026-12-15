# GT Files para macOS

[English](#english)

A [prévia 2 do GT Files 0.0.14 para macOS](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14) reúne Apple Silicon e Intel em um único aplicativo. O alvo mínimo de compilação é o macOS 12. Os testes automatizados passaram no macOS 15 em [Apple Silicon](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154292) e [Intel](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154420).

## Baixar e abrir

1. Baixe `GTFiles-0.0.14-macos.2-universal.zip` e `SHA256SUMS-macos.2` da release 0.0.14. Salve os dois na mesma pasta.
2. Nessa pasta, execute `grep '  GTFiles-0.0.14-macos.2-universal.zip$' SHA256SUMS-macos.2 | shasum -a 256 -c -` no Terminal. Confira se o nome do ZIP aparece com `OK`.
3. Extraia o ZIP pelo Finder e abra **GT Files.app**. Use uma pasta com cópias de teste. **Excluir é permanente** e não envia arquivos à Lixeira.

O pacote tem assinatura local ad hoc. O macOS pode bloquear a abertura porque a prévia não tem assinatura Developer ID nem notarização da Apple. Consulte as [orientações da Apple](https://support.apple.com/pt-br/102445) ou compile o aplicativo a partir dos fontes.

## Compilar no Mac

Use a tag [`v0.0.14-macos.2`](https://github.com/germanohs/gtfiles/tree/v0.0.14-macos.2) para compilar o aplicativo, com Rust estável instalado pelo rustup e as ferramentas de linha de comando do Xcode. Na pasta que contém `Cargo.toml`, execute os comandos abaixo. O primeiro instala as bibliotecas Rust das duas arquiteturas. O segundo executa os testes com o caminho físico da pasta temporária. O terceiro gera o pacote universal.

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
TMPDIR="$(cd "${TMPDIR:-/tmp}" && pwd -P)" MACOSX_DEPLOYMENT_TARGET=12.0 cargo test --locked
bash scripts/build-macos.sh
```

O script gera `target/macos/GTFiles-0.0.14-macos-universal.zip` e preserva o número da versão nas duas compilações.

Para testar apenas na arquitetura do Mac atual, execute `MACOSX_DEPLOYMENT_TARGET=12.0 cargo run --locked` na raiz do projeto.

## Como validar a prévia

1. Abra uma pasta, crie uma aba com ⌘T e use ⌘L para digitar um caminho. Crie um arquivo pelo Finder e confira se a lista se atualiza.
2. Copie arquivos com espaços e acentos usando ⌘C e ⌘V nos dois sentidos entre o Finder e o GT Files. Dentro do GT Files, ⌘X seguido de ⌘V move os arquivos.
3. Copie um arquivo grande no mesmo volume APFS e confira o conteúdo. Edite a cópia e confirme que o original permaneceu intacto. Repita entre volumes para exercitar a cópia por blocos.
4. Abra a pesquisa avançada com ⌘⇧F, pesquise por conteúdo e exporte os resultados. Use ⌘⇧. para mostrar ou ocultar arquivos ocultos.
5. Se houver um servidor SMB, digite `smb://servidor/compartilhamento` na barra de endereço. Informe a senha apenas no diálogo do macOS.

O GT Files salva as preferências em `~/Library/Application Support/GTFiles/GTFiles.conf` e o diagnóstico de falhas em `~/Library/Logs/GTFiles/last-error.log`. Para pesquisa em PDF e arquivos compactados, as ferramentas opcionais são `pdftotext` e `7zz`. O aplicativo também procura nos diretórios de binários do Homebrew.

## Repetir os testes publicados

[Resultados e método](benchmark/README.pt-BR.md#macos--0014) · [Pacote de testes](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-macos.2-benchmarks.zip) · [SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/SHA256SUMS-macos.2)

1. Guarde os dois ZIPs da prévia 2 e `SHA256SUMS-macos.2` na mesma pasta. Confira ambos com `shasum -a 256 -c SHA256SUMS-macos.2`. Extraia os arquivos. Coloque `GT Files.app` ao lado dos scripts ou em `/Applications`.
2. Em uma pasta gravável no APFS, abra [benchmark-macos.command](../scripts/benchmark-macos.command) com dois cliques. Permita ao Terminal automatizar o Finder quando solicitado. O teste gera suas próprias amostras e uma imagem APFS expansível de até 4 GiB. Deixe a VM ligada e aguarde o término. O script apaga as cópias verificadas e ejeta a imagem temporária. Veja `macos.csv` e `resumo.txt` em `Copy-*`.
3. Quando as cópias terminarem, abra [benchmark-spotlight.command](../scripts/benchmark-spotlight.command) ao lado de `bench_macos_search`. O teste aguarda o Spotlight indexar a amostra. Se o limite de cinco minutos expirar, use `./benchmark-spotlight.command --resume Busca-XXXXXXXX` no Terminal, substituindo o nome pelo indicado na tela. Veja `macos-search.csv` em `~/GTFiles-Bench/Busca-*`.

Para repetir somente a cópia de 1 GiB entre volumes da prévia 2, execute `./benchmark-macos.command cross-large` na pasta dos scripts. Para os quatro cenários históricos da [prévia 1](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14-macos.1), use o aplicativo daquela prévia.

Os scripts usam o Perl incluído no Sonoma. O teste de cópia aceita os argumentos `small`, `large`, `cross-small` e `cross-large` para escolher cenários. Ao rodar todos com dois cliques, a ordem padrão é essa. Para compilar o [programa de busca](../examples/bench_macos_search.rs) no Mac com os fontes atuais, rode `GT_NO_BUMP=1 cargo build --release --locked --no-default-features --example bench_macos_search` e copie o executável de `target/release/examples/` para a pasta do script. O código que gera os gráficos e os testes está em `main`. A tag da prévia identifica o aplicativo medido.

## Comparar outra pasta com o Finder

Use o [script de comparação](../scripts/benchmark-finder.py) com Python 3.9 ou superior em uma sessão gráfica. Na raiz do código-fonte, ajuste os caminhos para duas pastas existentes. Use uma origem com arquivos de teste comuns, sem links ou pacotes de aplicativos. A pasta de trabalho deve ficar fora da origem e ter espaço para uma cópia.

```bash
python3 scripts/benchmark-finder.py "$HOME/Amostra" "$HOME/Trabalho" \
  --gt "/Applications/GT Files.app" --rodadas 5 --csv resultados.csv
```

Autorize a automação do Finder se o macOS solicitar. O teste alterna a ordem dos aplicativos, descarta o aquecimento e calcula as medianas. A conferência por SHA-256 fica fora do cronômetro. Escolha um novo nome para o CSV a cada execução. No mesmo volume APFS pode haver clonagem de blocos. Registre as cópias entre volumes como um cenário separado.

## Limites

- Para transferir arquivos do GT Files para outro aplicativo, use copiar e colar. O arraste para fora da janela ainda não está implementado.
- Use o Finder para copiar ou apagar pacotes de aplicativos completos. A varredura do GT Files preserva pacotes `.app` que contêm `Contents/Info.plist`, pois eles podem depender de links internos.
- O Finder gerencia a montagem e a ejeção de discos e a descoberta de servidores. O GT Files permite conectar um compartilhamento SMB pelo nome e navegar pelos volumes montados.
- Esta prévia opera com as permissões do usuário. A administração de compartilhamentos Samba e o índice opcional de trigramas continuam específicos do Linux.

## Compilação manual no GitHub

Em **Actions → macOS → Run workflow**, o [fluxo de compilação](../.github/workflows/macos.yml) testa o programa em Intel e Apple Silicon. Em paralelo, gera o ZIP universal, verifica a assinatura após a extração e captura a primeira janela. O ZIP, o SHA-256 e a captura ficam nos artefatos da execução. A opção **Build only the universal search benchmark helper** gera apenas o programa de teste de busca para as duas arquiteturas.

## English

The [second macOS preview](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14) targets macOS 12 or later on Apple Silicon and Intel. Automated tests passed on [Apple Silicon](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154292) and [Intel](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154420) running macOS 15. Download the universal ZIP and `SHA256SUMS-macos.2` from that release. In the download folder, run `grep '  GTFiles-0.0.14-macos.2-universal.zip$' SHA256SUMS-macos.2 | shasum -a 256 -c -`. Check for `OK`, extract the archive and open **GT Files.app**.

This test build has an ad hoc signature. It lacks a Developer ID signature and Apple notarization, so macOS may block it. See [Apple’s guidance](https://support.apple.com/en-us/102445). To build locally, install stable Rust with rustup and Xcode Command Line Tools. Run the commands under [Compilar no Mac](#compilar-no-mac) from the project root.

Use disposable files for testing. **Deletion is permanent.** Use copy and paste to send files to Finder or another app. Use Finder to manage disks and copy or delete entire app bundles. SMB connections use macOS authentication. Administrator operations and the Linux-only optional index are unavailable. The manual macOS workflow tests both architectures and prepares an artifact without publishing a release.

### Reproduce the benchmarks

[Results and methodology](benchmark/README.md#macos--0014) · [Benchmark kit](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/GTFiles-0.0.14-macos.2-benchmarks.zip) · [SHA-256](https://github.com/germanohs/gtfiles/releases/download/v0.0.14/SHA256SUMS-macos.2)

Keep both preview 2 ZIP files and `SHA256SUMS-macos.2` together and run `shasum -a 256 -c SHA256SUMS-macos.2` before extraction. Put `GT Files.app` next to the scripts in a writable APFS folder or in `/Applications`.

1. Double-click `benchmark-macos.command` and allow Terminal to automate Finder. The script generates its own test data, mounts a temporary APFS sparse image of up to 4 GiB, removes verified copies and detaches the image. Results are in `Copy-*/macos.csv`.
2. After copying finishes, run `benchmark-spotlight.command` next to `bench_macos_search`. If Spotlight needs more than five minutes, run `./benchmark-spotlight.command --resume Busca-XXXXXXXX` with the run name shown in Terminal. Results are in `~/GTFiles-Bench/Busca-*/macos-search.csv`.

Run `./benchmark-macos.command cross-large` from the script folder to repeat only the 1 GiB cross-volume test for preview 2. Use the [first preview](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14-macos.1) for its four historical scenarios.

Both scripts use the Perl interpreter included with Sonoma. Build the application from `v0.0.14-macos.2`. For the universal search helper, run the **macOS** workflow on `main` with **Build only the universal search benchmark helper** selected.
