# Sombras projetadas

> *Tradução automática: esta página pode estar atrasada em relação à versão em inglês.*

Uma sombra projetada é uma sombra suave embaixo de um objeto, como se ele
flutuasse sobre a página. É uma cópia da silhueta do objeto na cor da sombra,
deslocada e desfocada.

## Para acrescentar uma sombra projetada {#create}

1. Escolha a ferramenta [[tool.drop_shadow]] no submenu Efeitos.
2. Arraste a partir de um objeto até onde a sombra deve cair.

Molduras de recorte e grupos também recebem sombras: uma moldura projeta a
sombra do que mostra (o preenchimento e o conteúdo dentro dela), e um grupo a
sombra de cada objeto. Um clique numa sombra com a ferramenta [[tool.pick]]
seleciona o objeto dela; com a ferramenta [[tool.drop_shadow]] mostra as alças
da sombra, e arrastar a sombra a move. As sombras aparecem em PDFs exportados
e impressos, com a cor, a opacidade e o esfumado.

Um clique duplo numa sombra com a ferramenta [[tool.pick]] escolhe a
ferramenta [[tool.drop_shadow]] para o objeto dela, com as alças da sombra na
página e as configurações na barra de propriedades. Clique com o botão direito
num objeto com sombra e escolha [[context.edit_shadow]], ou use o mesmo botão
na seção da sombra do painel Propriedades, para fazer o mesmo. Um objeto com
sombra própria é sempre selecionado com um clique nele, também onde a sombra de
outro objeto cai sobre ele.

## Configurações {#settings}

Na barra de propriedades:

- o **deslocamento** da sombra (2 mm para a direita e 2 mm para baixo de
  início);
- a **opacidade** (50% de início);
- o **esmaecimento**, quão suave é a borda (15% de início);
- a **cor** (preto de início).

Uma mudança ali vale na hora para os objetos selecionados, também para um
objeto que ainda não tem sombra: escolha Plana, ou uma borda, para dar a ele
esse tipo de sombra diretamente. As alças da sombra podem ser pegas um pouco
fora dos quadrados.

[[menu.object > menu.object.effect_group > menu.object.clear_effect]] remove a sombra. Para copiar a sombra
de outro objeto, use
[[menu.object > menu.object.effect_group > menu.object.copy_effect > menu.object.copy_shadow_from]].

Selecione uma sombra separada. Arraste com [[tool.interactive_fill]] para
aplicar um gradiente de cor ou com [[tool.transparency]] para variar a
opacidade ao longo do arraste. As bordas suaves da sombra são preservadas.
