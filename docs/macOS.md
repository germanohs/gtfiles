# GT Files para macOS

[English](#english)

Esta prévia usa o código da versão 0.0.14. O alvo mínimo configurado é o macOS 12. A compilação cruzada no Linux verificou o código para Apple Silicon e Intel. A execução dos testes e a abertura da janela em um Mac ainda precisam de validação.

## Testar no Mac

Use o código desta prévia, com Rust estável instalado pelo rustup e as ferramentas de linha de comando do Xcode. Na pasta que contém `Cargo.toml`, execute os comandos abaixo. O primeiro instala as bibliotecas Rust das duas arquiteturas. O segundo executa os testes com o caminho físico da pasta temporária. O terceiro gera o pacote universal.

```bash
rustup target add aarch64-apple-darwin x86_64-apple-darwin
TMPDIR="$(cd "${TMPDIR:-/tmp}" && pwd -P)" MACOSX_DEPLOYMENT_TARGET=12.0 cargo test --locked
bash scripts/build-macos.sh
```

Abra `target/macos/GTFiles-0.0.14-macos-universal.zip` no Finder e depois abra **GT Files.app**. O script usa uma assinatura local ad hoc e preserva o número da versão nas duas compilações. O pacote de teste não possui assinatura Developer ID nem notarização da Apple.

Para testar apenas na arquitetura do Mac atual, execute `MACOSX_DEPLOYMENT_TARGET=12.0 cargo run --locked` na raiz do projeto.

## Como validar a prévia

Use cópias de arquivos em uma pasta de teste. **Excluir é permanente** e não envia os itens à Lixeira.

1. Abra uma pasta, crie uma aba com ⌘T e use ⌘L para digitar um caminho. Crie um arquivo pelo Finder e confira se a lista se atualiza.
2. Copie arquivos com espaços e acentos usando ⌘C e ⌘V nos dois sentidos entre o Finder e o GT Files. Dentro do GT Files, ⌘X seguido de ⌘V move os arquivos.
3. Copie um arquivo grande no mesmo volume APFS e confira o conteúdo. Edite a cópia e confirme que o original permaneceu intacto. Repita entre volumes para exercitar a cópia por blocos.
4. Abra a pesquisa avançada com ⌘⇧F, pesquise por conteúdo e exporte os resultados. Use ⌘⇧. para mostrar ou ocultar arquivos ocultos.
5. Se houver um servidor SMB, digite `smb://servidor/compartilhamento` na barra de endereço. Informe a senha apenas no diálogo do macOS.

O GT Files salva as preferências em `~/Library/Application Support/GTFiles/GTFiles.conf` e o diagnóstico de falhas em `~/Library/Logs/GTFiles/last-error.log`. Para pesquisa em PDF e arquivos compactados, as ferramentas opcionais são `pdftotext` e `7zz`. O aplicativo também procura nos diretórios de binários do Homebrew.

## Limites

- Para transferir arquivos do GT Files para outro aplicativo, use copiar e colar. O arraste para fora da janela ainda não está implementado.
- Use o Finder para copiar ou apagar pacotes de aplicativos completos. A varredura do GT Files preserva pacotes `.app` que contêm `Contents/Info.plist`, pois eles podem depender de links internos.
- O Finder gerencia a montagem e a ejeção de discos e a descoberta de servidores. O GT Files permite conectar um compartilhamento SMB pelo nome e navegar pelos volumes montados.
- Esta prévia opera com as permissões do usuário. A administração de compartilhamentos Samba e o índice opcional de trigramas continuam específicos do Linux.

## Compilação manual no GitHub

O fluxo [macOS](../.github/workflows/macos.yml) é manual. Quando estiver na branch padrão do repositório, a opção **Actions → macOS → Run workflow** executará os testes em Mac Intel e Apple Silicon. Se os testes passarem, o fluxo gerará o ZIP universal, verificará a assinatura após a extração e tentará capturar a primeira janela. Os arquivos ficam nos artefatos da execução. O fluxo não publica releases.

## English

This experimental port targets macOS 12 or later on Apple Silicon and Intel. The Rust code has been cross-compiled on Linux. Native tests and the app window still need verification on a Mac.

With stable Rust from rustup and Xcode Command Line Tools installed, run the commands under [Testar no Mac](#testar-no-mac) from the project root. Extract the ZIP in `target/macos` and open **GT Files.app**. This is an ad hoc signed test build without Developer ID signing or Apple notarization.

Use disposable files for testing. **Deletion is permanent.** Use copy and paste to send files to Finder or another app. Use Finder to manage disks and copy or delete entire app bundles. SMB connections use macOS authentication. Administrator operations and the Linux-only optional index are unavailable. The manual macOS workflow tests both architectures and prepares an artifact without publishing a release.
