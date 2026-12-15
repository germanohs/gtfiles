# GT Files para macOS

[English](#english)

O [GT Files 0.0.14 para macOS](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14) reúne Apple Silicon e Intel em um único aplicativo. O alvo mínimo de compilação é o macOS 12. Os testes automatizados passaram no macOS 15 em [Apple Silicon](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154292) e [Intel](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154420).

## Baixar e abrir

1. Baixe `GTFiles-0.0.14-macos.2-universal.zip` e `SHA256SUMS` da release 0.0.14. Salve os dois na mesma pasta.
2. Nessa pasta, execute `grep -F '  GTFiles-0.0.14-macos.2-universal.zip' SHA256SUMS | shasum -a 256 -c -` no Terminal. Confira se o nome do ZIP aparece com `OK`.
3. Extraia o ZIP pelo Finder e abra **GT Files.app**. Use uma pasta com cópias de teste. **Excluir é permanente** e não envia arquivos à Lixeira.

O pacote tem assinatura local ad hoc. O macOS pode bloquear a abertura porque o aplicativo não tem assinatura Developer ID nem notarização da Apple. Consulte as [orientações da Apple](https://support.apple.com/pt-br/102445) ou compile o aplicativo a partir dos fontes.

## Compilar no Mac

Use a tag [`v0.0.14-macos.2`](https://github.com/germanohs/gtfiles/tree/v0.0.14-macos.2) para compilar o aplicativo, com Rust estável instalado pelo rustup e as ferramentas de linha de comando do Xcode. Na pasta que contém `Cargo.toml`, execute os comandos abaixo. O primeiro instala as bibliotecas Rust das duas arquiteturas. O segundo executa os testes com o caminho físico da pasta temporária. O terceiro gera o pacote universal.

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
TMPDIR="$(cd "${TMPDIR:-/tmp}" && pwd -P)" MACOSX_DEPLOYMENT_TARGET=12.0 cargo test --locked
bash scripts/build-macos.sh
```

O script gera `target/macos/GTFiles-0.0.14-macos-universal.zip` e preserva o número da versão nas duas compilações.

Para testar apenas na arquitetura do Mac atual, execute `MACOSX_DEPLOYMENT_TARGET=12.0 cargo run --locked` na raiz do projeto.

## Como testar o aplicativo

1. Abra uma pasta, crie uma aba com ⌘T e use ⌘L para digitar um caminho. Crie um arquivo pelo Finder e confira se a lista se atualiza.
2. Copie arquivos com espaços e acentos usando ⌘C e ⌘V nos dois sentidos entre o Finder e o GT Files. Dentro do GT Files, ⌘X seguido de ⌘V move os arquivos.
3. Copie um arquivo grande no mesmo volume APFS e confira o conteúdo. Edite a cópia e confirme que o original permaneceu intacto. Repita entre volumes para exercitar a cópia por blocos.
4. Abra a pesquisa avançada com ⌘⇧F, pesquise por conteúdo e exporte os resultados. Use ⌘⇧. para mostrar ou ocultar arquivos ocultos.
5. Se houver um servidor SMB, digite `smb://servidor/compartilhamento` na barra de endereço. Informe a senha apenas no diálogo do macOS.

O GT Files salva as preferências em `~/Library/Application Support/GTFiles/GTFiles.conf` e o diagnóstico de falhas em `~/Library/Logs/GTFiles/last-error.log`. Para pesquisa em PDF e arquivos compactados, as ferramentas opcionais são `pdftotext` e `7zz`. O aplicativo também procura nos diretórios de binários do Homebrew.

## Repetir os testes publicados

Os [resultados e dados brutos](benchmark/README.pt-BR.md#macos--0014) e os scripts estão no repositório. O ZIP do aplicativo contém apenas o GT Files.

1. Salve [benchmark-macos.command](../scripts/benchmark-macos.command) ao lado de `GT Files.app` em uma pasta gravável no APFS. Abra o Terminal nessa pasta.
2. Para copiar 10.000 arquivos de 4 KiB no mesmo volume e entre volumes, execute `/usr/bin/perl benchmark-macos.command small cross-small`. Permita que o Terminal automatize o Finder. Para o arquivo de 1 GiB entre volumes, use `/usr/bin/perl benchmark-macos.command cross-large`.
3. Aguarde a conclusão. O script cria amostras e uma imagem APFS expansível de até 4 GiB, verifica as cópias, remove as amostras e ejeta a imagem. Veja `macos.csv` e `resumo.txt` na pasta `Copy-*`.
4. Para medir a busca, compile o [programa de teste](../examples/bench_macos_search.rs) com `GT_NO_BUMP=1 cargo build --release --locked --no-default-features --example bench_macos_search` na raiz do código-fonte. Coloque `target/release/examples/bench_macos_search` ao lado de [benchmark-spotlight.command](../scripts/benchmark-spotlight.command) e execute `/usr/bin/perl benchmark-spotlight.command` nessa pasta. O Spotlight precisa indexar a amostra. Se o limite de cinco minutos expirar, use `/usr/bin/perl benchmark-spotlight.command --resume Busca-XXXXXXXX` com o nome indicado no Terminal.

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
- O GT Files opera com as permissões do usuário. A administração de compartilhamentos Samba e o índice opcional de trigramas continuam específicos do Linux.

## Compilação manual no GitHub

Em **Actions → macOS → Run workflow**, o [fluxo de compilação](../.github/workflows/macos.yml) testa o programa em Intel e Apple Silicon. Em paralelo, gera o ZIP universal, verifica a assinatura após a extração e captura a primeira janela. O ZIP, o SHA-256 e a captura ficam nos artefatos da execução. A opção **Build only the universal search benchmark helper** gera apenas o programa de teste de busca para as duas arquiteturas.

## English

The [macOS release](https://github.com/germanohs/gtfiles/releases/tag/v0.0.14) targets macOS 12 or later on Apple Silicon and Intel. Automated tests passed on [Apple Silicon](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154292) and [Intel](https://github.com/germanohs/gtfiles/actions/runs/49448315070/job/152215154420) running macOS 15. Download the universal ZIP and `SHA256SUMS` from that release. In the download folder, run `grep -F '  GTFiles-0.0.14-macos.2-universal.zip' SHA256SUMS | shasum -a 256 -c -`. Check for `OK`, extract the archive and open **GT Files.app**.

The app has an ad hoc signature. It lacks a Developer ID signature and Apple notarization, so macOS may block it. See [Apple’s guidance](https://support.apple.com/en-us/102445). To build locally, install stable Rust with rustup and Xcode Command Line Tools. Run the commands under [Compilar no Mac](#compilar-no-mac) from the project root.

Use disposable files for testing. **Deletion is permanent.** Use copy and paste to send files to Finder or another app. Use Finder to manage disks and copy or delete entire app bundles. SMB connections use macOS authentication. Administrator operations and the Linux-only optional index are unavailable. The manual macOS workflow tests both architectures and prepares an artifact without publishing a release.

### Reproduce the benchmarks

The [results and raw data](benchmark/README.md#macos--0014) and scripts live in the repository. The app ZIP contains only GT Files.

1. Save [benchmark-macos.command](../scripts/benchmark-macos.command) next to `GT Files.app` in a writable APFS folder. Open Terminal in that folder.
2. Run `/usr/bin/perl benchmark-macos.command small cross-small` for the two small-file scenarios. Allow Terminal to automate Finder. For the 1 GiB cross-volume run, use `/usr/bin/perl benchmark-macos.command cross-large`.
3. The script creates samples, mounts a temporary APFS disk image of up to 4 GiB, verifies the copies, removes samples and detaches the image. See `Copy-*/macos.csv` and `resumo.txt`.
4. For content search, run `GT_NO_BUMP=1 cargo build --release --locked --no-default-features --example bench_macos_search` from the source root. Place `target/release/examples/bench_macos_search` next to [benchmark-spotlight.command](../scripts/benchmark-spotlight.command) and run `/usr/bin/perl benchmark-spotlight.command` there. If Spotlight needs more than five minutes to index the sample, run `/usr/bin/perl benchmark-spotlight.command --resume Busca-XXXXXXXX` with the folder name shown in Terminal.
