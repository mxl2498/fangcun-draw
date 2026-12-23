# Trabalhar com páginas

> *Tradução automática: esta página pode estar atrasada em relação à versão em inglês.*

## Mover-se entre páginas {#go-to-page}

- Clique em uma guia de página embaixo da janela de desenho, ou use o
  navegador de páginas ao lado delas (primeira, anterior, próxima e última
  página).
- Pressione <kbd>PgUp</kbd> ou <kbd>PgDn</kbd>.
- Escolha [[menu.layout > menu.layout.go_to_page]], digite o número da página na
  caixa de diálogo [[dialog.go_to_page]] e clique em [[dialog.ok]].

![A caixa de diálogo Ir para a página](../../img/pages-layout-pages-go-to-page.png)

## O painel Páginas {#pages-docker}

O painel [[docker.pages]] lista as páginas do desenho. Clique em uma página para
ir até ela. Os botões [[menu.layout.insert_page]], [[menu.layout.delete_page]]
e [[menu.layout.duplicate_page]] agem sobre a página atual, e
[[menu.view.page_sorter]] mostra todas as páginas em miniatura. Abra-o em
[[menu.window > menu.window.dockers]].

![O painel Páginas](../../img/pages-layout-pages-pages-docker.png)

## Alterar várias páginas de uma vez {#batch-pages}

Primeiro escolha as páginas, de qualquer destas formas:

- Marque a caixa ao lado de cada página no painel [[docker.pages]];
  <kbd>Shift</kbd>+clique numa caixa marca todas as páginas desde a última
  marcada.
- [[menu.layout > menu.layout.select_all_pages]] escolhe todas as páginas.
- [[menu.layout > menu.layout.select_pages]] liga a Visualização de várias
  páginas, onde um clique escolhe uma página (<kbd>Shift</kbd> para um
  intervalo, <kbd>Ctrl</kbd> para uma a mais ou a menos) e um arrasto escolhe
  todas as páginas que toca. Escolha o comando de novo para voltar a escolher
  objetos.

As páginas escolhidas ficam contornadas, e o painel [[docker.pages]] mostra o
que se pode fazer com todas elas num só passo de desfazer:

- [[pages.batch_rotate_left]] e [[pages.batch_rotate_right]] giram cada página
  um quarto de volta, com o que está nela; [[pages.batch_rotate_half]] vira o
  conteúdo de cabeça para baixo. Digite um [[pages.batch_angle]] e clique em
  [[pages.batch_rotate]] para qualquer outro ângulo.
- [[pages.batch_flip_h]] e [[pages.batch_flip_v]] espelham o que está em cada
  página.
- Digite uma [[pages.batch_scale]] e clique em [[pages.batch_scale_apply]] para
  aumentar ou diminuir o conteúdo, ou digite um [[pages.batch_size]] e clique
  em [[pages.batch_size_apply]] para dar esse tamanho a todas as páginas
  escolhidas.
- [[pages.batch_delete]] remove-as; uma página sempre fica.
- [[pages.batch_clear]] não deixa nenhuma página escolhida.

## Páginas-mestre {#master-pages}

Uma página-mestre guarda o que várias páginas têm em comum: cabeçalho e
rodapé, números de página, uma moldura. Cada página-mestre tem uma letra (A,
B, C...) e aparece só nas páginas onde foi aplicada, então um livro pode ter
uma página-mestre para as aberturas de capítulo e outra para o miolo. O que
você desenhar numa página-mestre aparece na hora em todas as páginas dela.

O topo do painel [[docker.pages]] ([[menu.layout > menu.layout.master_pages]])
lista as páginas-mestre, cada uma com a sua miniatura; com páginas lado a lado
mostra a página da esquerda e a da direita juntas.

- [[pages.master_new]] cria a próxima letra. A primeira página-mestre vai para
  todas as páginas; com páginas lado a lado tem uma camada para as páginas da
  esquerda e outra para as da direita. [[pages.master_duplicate]] começa de uma
  cópia da escolhida, e [[pages.master_delete]] a remove.
- Clique numa página-mestre para escolhê-la: mude o [[pages.master_prefix]] e o
  [[pages.master_name]], use [[pages.master_apply_current]], ou digite páginas
  como 1-4, 7 em [[pages.master_apply_pages]] e clique em [[pages.master_apply]].
- [[pages.master_edit]], ou um duplo clique na miniatura, vai para uma página
  dela e ativa a sua camada, para que o que você desenhar vá para a
  página-mestre.
- Clique com o botão direito na página e escolha [[pages.master_menu]] para dar
  a essa página outra página-mestre, [[pages.master_none]], ou uma nova.

A lista de páginas mostra a letra da página-mestre de cada página, e uma página
acrescentada depois de outra recebe a página-mestre dela. As camadas mestre que
não pertencem a nenhuma página-mestre continuam aparecendo em todas as páginas,
como antes.

## Inserir páginas {#insert-page}

1. Escolha [[menu.layout > menu.layout.insert_page]], ou clique em um dos botões
   de inserir do navegador de páginas (eles acrescentam de uma vez uma página do
   tamanho atual antes ou depois da página atual).
2. Na caixa de diálogo [[dialog.insert_page]], defina o
   [[dialog.number_of_pages]] e escolha [[dialog.before]] ou [[dialog.after]]
   da página atual.
3. Clique em [[dialog.ok]].

![A caixa de diálogo Inserir página](../../img/pages-layout-pages-insert-page.png)

## Excluir páginas {#delete-page}

[[menu.layout.delete_page]] pergunta quais páginas excluir: o número da página
em [[dialog.delete_page_from]] (de início, a página atual) e, para excluir um
intervalo, [[dialog.delete_through]] com a última página dele. Todas saem em
um passo só, que [[menu.edit.undo]] desfaz. Um desenho mantém pelo menos uma
página. [[page_tab.delete]] no menu de uma aba de página exclui essa página na
hora.

## Duplicar uma página {#duplicate-page}

1. Escolha [[menu.layout > menu.layout.duplicate_page]], ou clique com o
   botão direito na guia da página e escolha [[menu.layout.duplicate_page]].
2. Em [[dialog.insert_new_page]], escolha [[dialog.before_selected_page]]
   ou [[dialog.after_selected_page]].
3. Escolha [[dialog.copy_layers_only]] para uma página com as mesmas
   camadas e nada nelas, ou [[dialog.copy_layers_and_contents]] para
   copiar também os objetos.
4. Clique em [[dialog.ok]]. A cópia passa a ser a página atual;
   [[menu.edit > menu.edit.undo]] a remove.

O menu da guia da página também tem [[page_tab.insert_after]],
[[page_tab.insert_before]], [[page_tab.delete]] e
[[menu.layout.switch_orientation]].

## Renomear uma página {#rename-page}

Escolha [[menu.layout > menu.layout.rename_page]], ou clique duas vezes na guia
da página. Digite o [[dialog.page_name]] e clique em [[dialog.ok]].

![A caixa de diálogo Renomear página](../../img/pages-layout-pages-rename-page.png)

## Tamanho e orientação da página {#page-size}

[[menu.layout > menu.layout.page_size]] abre a caixa de diálogo
[[dialog.page_size]]:

1. Digite a [[dialog.width]] e a [[dialog.height]]; [[dialog.swap]] as troca.
2. Marque [[dialog.apply_all_pages]] para mudar todas as páginas, ou deixe
   desmarcado para mudar só a página atual.
3. Clique em [[dialog.ok]].

![A caixa de diálogo Tamanho da página](../../img/pages-layout-pages-page-size.png)

[[menu.layout.switch_orientation]] alterna a página entre retrato e paisagem.
Sem nada selecionado, a barra de propriedades da ferramenta [[tool.pick]]
também define o tamanho e a orientação da página. A lista de tamanhos dela tem
A4, Carta, A5, A3 e Ofício primeiro, depois os tamanhos que você salvou,
depois cerca de 130 tamanhos em grupos (ISO A, ISO B e JIS B, América do
Norte, gráfica, cartazes e faixas, envelopes, cartões e postais, foto, telas e
redes sociais, anúncios da web). **Personalizado...** abre a caixa de diálogo
Tamanho da página, e **Editar esta lista...** abre as opções do documento no
tamanho da página, onde você pode salvar um tamanho com um nome. As
configurações completas da página estão em
[Opções do documento](document-options.md#page-size).

Páginas que você acrescenta, e a primeira camada delas, recebem nomes no
idioma da interface.

## Números de página {#page-numbers}

[[menu.layout > menu.layout.insert_page_number]] coloca um número de página
[[menu.layout.page_number_active]], [[menu.layout.page_number_all]],
[[menu.layout.page_number_odd]] ou [[menu.layout.page_number_even]]. Os números
em camadas mestras mostram o número certo em cada página.
[[menu.object > menu.object.insert > menu.object.insert_page_number]] coloca um
no texto que você está editando.

[[menu.layout > menu.layout.page_number_settings]] define a aparência deles:

- [[dialog.start_at]]: o primeiro número;
- [[dialog.prefix]] e [[dialog.suffix]]: texto em volta do número, como
  "Página ";
- [[dialog.number_style]]: [[dialog.style_arabic]],
  [[dialog.style_roman_upper]], [[dialog.style_roman_lower]],
  [[dialog.style_alpha_upper]] ou [[dialog.style_alpha_lower]];
- [[dialog.page_number_position]]: [[dialog.pos_bottom_center]],
  [[dialog.pos_bottom_outer]], [[dialog.pos_top_center]] ou
  [[dialog.pos_top_outer]].

![A caixa de diálogo Configurações de número de página](../../img/pages-layout-pages-page-numbers.png)

## Fundo da página {#background}

[[menu.layout > menu.layout.page_background]] define a cor atrás de todas as
páginas; veja [Opções do documento](document-options.md#background).
