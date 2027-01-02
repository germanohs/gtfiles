# Interface Rune, teclado e idiomas

[Instruções para agentes](../../AGENTS.md) · [Arquitetura](ARQUITETURA.md) · [Validação](VALIDACAO.md)

A janela usa [kit-rune](../../vendor/kit-rune/src/lib.rs) e Wayland. Comece pelo componente do GT Files mais próximo. A [galeria do kit](../../vendor/kit-rune/examples/galeria/main.rs) mostra os controles disponíveis. Alterações em `vendor/kit-rune` afetam o kit inteiro; mantenha o comportamento específico do gerenciador em `src/gui/`.

## Onde mexer

| Objetivo | Arquivos | Cuidados |
| --- | --- | --- |
| Página, navegação e janela | [Janela](../../src/gui.rs), [GtApp](../../src/gui/app.rs), [Page](../../src/gui/pages.rs) | `View::view` monta a tela conforme o espaço disponível. `View::poll` recebe novidades. Registre a página na navegação e no despacho de renderização. |
| Botão, ícone, campo ou opção | [Controles](../../src/gui/controls.rs), [ícones](../../src/gui/icons.rs), [formulário de pesquisa](../../src/gui/pages/search/form.rs) | Use `tool` para ícone com nome e dica, `quiet` para ação discreta e `checkbox` para preservar as métricas de altura do tema. |
| Tecla, menu ou barra | [Atalhos](../../src/gui/app/shortcuts.rs), [ações](../../src/gui/app/actions.rs), [barra](../../src/gui/app/toolbar.rs), [menus](../../src/gui/menus.rs) | Faça teclado, botão e menu chamarem a mesma ação e aplicarem os mesmos critérios de disponibilidade. |
| Lista ou resultados | [Lista virtual](../../src/gui/filelist.rs), [ordenação](../../src/gui/sorting.rs), [resultados](../../src/gui/pages/search/results.rs) | Preserve virtualização, seleção, âncora de rolagem e edição de nomes. Converta a linha no item certo após cada filtro. |
| Preferência | [Configurações](../../src/gui/pages/settings.rs), [modelo](../../src/core/settings.rs), [persistência](../../src/app/settings_store.rs) | Defina o padrão, normalize valores antigos, aplique a mudança e confira a reabertura do perfil. |
| Resposta demorada | [Request](../../src/gui/background.rs), [eventos](../../src/gui/app/events.rs), [prévia](../../src/gui/details/preview.rs) | Mostre espera, erro e resultado vazio. Troque a solicitação quando mudar o contexto. Evite E/S durante o desenho. |

## Como criar um controle

1. **Estado.** Decida se o valor é temporário do formulário, próprio da aba ou persistente. Se for um critério, siga [SearchForm::to_request](../../src/gui/pages/search.rs) até `SearchRequest`. Garanta que limpar o formulário também restaure o valor.
2. **Identidade.** Atribua uma `.key(...)` estável e única no contexto, independente da tradução e da posição após ordenar. Use rótulo, papel acessível, indicação de foco e descrição da ação. Um ícone sozinho precisa de nome.
3. **Aparência.** Use as cores, tipografia e métricas de `Kit` e os componentes do [tema](../../vendor/kit-rune/src/theme.rs). Verifique temas claro e escuro, contraste e mensagens com várias linhas. Associe o erro ao campo e dê uma indicação além da cor; `complaint` usa `role("alert")`.
4. **Tamanho.** Use a largura útil da página, descontada a navegação. Respeite `MIN_WINDOW_WIDTH` e `MIN_WINDOW_HEIGHT` (480 × 420 pontos). Na pesquisa, verifique a mudança de disposição em torno de `SIDE_BY_SIDE_W` (860 pontos de conteúdo), com rolagem e botões alcançáveis.
5. **Interação.** Em [on_key](../../src/gui/app/shortcuts.rs), respeite diálogos, campos de texto, renomeação e a página ativa. `Ctrl+C` em texto selecionado copia o texto. Uma tecla pressionada no diálogo de confirmação não deve executar uma ação na lista ao fundo.
6. **Conclusão.** Após erro, cancelamento ou fechamento, devolva o foco ao controle adequado. Para operações longas, preserve o progresso e a possibilidade de cancelar. Mostre a conclusão somente depois do evento correspondente.

## Português e inglês

Use as [macros do aplicativo](../../src/i18n.rs) com português primeiro e inglês depois: `t!("Copiar", "Copy")` para texto fixo e `tf!("{n} itens", "{n} items")` para texto formatado. Mantenha as mesmas variáveis nos dois idiomas, confira singular e plural e use os [formatadores existentes](../../src/core/models.rs) para números e tamanhos. Preserve chaves internas e caminhos ao trocar o idioma.

O idioma é global. Os testes que o mudam ficam no executável separado [tests/i18n.rs](../../tests/i18n.rs). Evite mudar esse estado durante testes paralelos da biblioteca.

## Antes de entregar a tela

- Rode os testes de [acessibilidade](../../src/gui/app/tests/acessibilidade.rs), [foco](../../src/gui/app/tests/foco.rs) e do componente alterado. Inclua navegação só por teclado, janelas pequenas, textos extensos e falhas de validação.
- Verifique na sessão Wayland as funções que dependem do sistema: seletor nativo, área de transferência, arrastar e soltar e posição da janela. Use o [perfil de teste](VALIDACAO.md#teste-manual-da-interface) e somente dados fictícios.
- Se uma tela documentada mudar, confira as [capturas](../images/), os manuais e o guia. Registre o que foi testado em janela real e o que foi coberto apenas por testes automatizados.
