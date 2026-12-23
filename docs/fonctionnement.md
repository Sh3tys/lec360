# Comment lec360 fonctionne

Pour qui veut modifier le code. Repère commun : x à droite, y vers le bas, z devant l'objectif avant.

## Le fichier `.360`

Deux pistes H.265 de 4096 x 1344 pixels, une par rangée de trois faces (gauche, avant, droite, puis dessous, arrière, dessus), au format EAC : l'angle, et non sa tangente, avance régulièrement dans chaque face. Les faces de côté sont à cheval sur les deux objectifs, avec une bande de 64 pixels vue par les deux.

La piste GPMF donne l'orientation, une valeur par image :

    direction_caméra = CORI[i] · direction_monde

- `CORI` : quaternion w, x, y, z en entiers 16 bits, à diviser par 32767. L'image `i` va avec la valeur `i` ; il peut y en avoir une ou deux de trop à la fin.
- `GRAV` : la gravité, dans le même repère que la caméra. Elle pointe vers le **bas**.
- `IORI` vaut toujours l'identité en mode 360 : ignoré.

**`CORI` dérive**, jusqu'à plusieurs dizaines de degrés sur un long clip. Un biais constant du gyroscope, environ 0,2°/s, l'explique presque entièrement : `src/orientation.rs` cherche celui qui rend la gravité la plus fixe possible, puis suit les lents changements qui restent.

**Suivre les virages** ne peut pas se contenter de la direction de l'objectif avant : elle pivote d'un coup quand il passe près de la verticale. On intègre donc la seule rotation autour de la verticale, avec un lent retour vers l'objectif.

## La jonction des deux objectifs

- La caméra a déjà aligné ce qui est loin : le décalage qui reste est d'un pixel environ, d'où la demi-face utile de 656,65 pixels au lieu de 656.
- **Teinte.** L'écart entre les objectifs change le long de la jonction et d'un instant à l'autre (soleil, goutte d'eau). Il est mesuré sur chaque image, dans la bande commune, par secteur, puis réparti entre les deux côtés et estompé sur 40°. Même image, même correction : l'aperçu et l'export sont identiques.
- **Objets proches.** Une main qui tient la caméra est vue à deux endroits différents, avec près de 10° d'écart. C'est ce que répare l'effet poisson.

## L'effet poisson

L'image s'arrondit et la jonction s'efface. La petite planète, elle, vient en dézoomant puis en regardant vers le bas : au-delà de 100° de champ, l'image plate laisse place à une projection de plus en plus ronde (`projection` dans `src/render.rs`).

`src/weld.rs` raccorde les objectifs, une fois par image :

1. **Lire** six anneaux autour de la jonction dans chaque objectif.
2. **Rapprocher** : chercher, colonne par colonne, de combien faire glisser les deux images l'une vers l'autre pour que leurs contours se rejoignent. Glisser a un prix : dans un ciel uni, rien ne bouge. La teinte compte plus que la lumière, car une main est souvent au soleil d'un côté et à l'ombre de l'autre.
3. **Fondre** l'écart de couleur qui reste, d'autant plus largement qu'on s'éloigne.
4. **Se souvenir** : une image isolée hésite. Les désaccords sont mêlés à ceux d'avant, et le glissement avance d'un tiers du chemin par image. Après un saut dans le clip, on repart de zéro.

Ce qu'un seul objectif a vu, tout contre la caméra, ne peut pas être complété : sa coupure est seulement fondue.

## Suivre une personne ou un objet

Trois petits réseaux de neurones, inclus dans le programme et exécutés par le processeur avec `rten`. Sources et licences : [models/NOTICE](../models/NOTICE).

| Réseau | Rôle |
|---|---|
| VitTrack | retrouver d'une image à l'autre ce qu'on lui a montré, quoi que ce soit |
| YOLOX-Nano | voir où sont les gens, et 79 sortes d'objets |
| person-reidentification-retail-0288 | reconnaître l'allure d'une personne parmi d'autres |

`src/pursuit.rs` décide, un relevé toutes les trois images :

1. Une petite image plate est dessinée autour du sujet, horizon droit : la jonction, le ciel et le dessous de la caméra ne sont pas des cas particuliers.
2. Au clic, on cherche une personne sous le pointeur, puis un objet connu. Sinon, l'application propose de suivre l'endroit d'après son image seule.
3. Chaque candidat est noté sur sa place attendue, sur l'avis de VitTrack et sur son allure comparée à celle des voisins. L'allure compte le plus : elle évite de changer de personne dans un groupe.
4. Mieux vaut ne rien suivre que suivre quelqu'un d'autre. Au premier doute, les derniers relevés sont retirés, et un candidat doit être confirmé plusieurs fois.
5. Le trajet est lissé sur une demi-seconde. Sujet caché, la vue attend, puis glisse le long de l'horizon vers l'endroit où il réapparaît.

`src/hunt.rs` calcule en arrière-plan : du clic à la fin de la partie gardée, puis en remontant jusqu'à son début, puis le reste. ffmpeg ne lit qu'à l'endroit : à rebours, les images sont décodées par paquets et retournées. Le trajet est gardé avec les réglages du clip ; interrompu, le calcul reprend où il en était. Un export demandé avant la fin garde sa propre copie des réglages et part quand elle est complète.

Limites :

- des tenues semblables peuvent être confondues après un passage caché ;
- un objet inconnu de YOLOX se perd s'il change beaucoup d'aspect ;
- la vue se retourne d'un coup si le sujet passe juste au-dessus ou au-dessous de la caméra, prix d'un horizon toujours droit ;
- en remontant le temps, les images en attente occupent jusqu'à 700 Mo.

## Pièges

- `ffmpeg -ss … -f rawvideo` peut répéter la première image : toujours `-fps_mode passthrough`.
- NVENC refuse au-delà d'un certain nombre de vidéos à la fois, même après un essai réussi : l'export passe alors à l'encodeur suivant.
- mpv jette une image que la fenêtre n'a pas dessinée en 200 ms, et ne l'annonce plus : il faut la redemander.
- Un fil qui dessine encore quand le programme se termine fait planter le pilote NVIDIA : `Hunt::stop` attend sa fin.
- Sous macOS, créer un contexte OpenGL avec glutin attend le fil principal, qui peut lui-même attendre : `src/gl_offscreen_mac.rs` s'en passe.
