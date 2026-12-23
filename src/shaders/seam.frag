// Écart de couleur entre les deux objectifs, mesuré dans leur bande commune.
// Une colonne par secteur autour de la jonction ; valeur = log(avant / arrière).

out vec4 o_ratio;
uniform float u_columns;

void main() {
    vec3 sum = vec3(0.0);
    float trusted = 0.0, total = 0.0;
    for (int j = -20; j <= 20; j++) {
        float s = float(j) * 0.25; // en secteurs ; écart type 2
        float weight = exp(-0.125 * s * s);
        float phi = (gl_FragCoord.x + s) / u_columns * 2.0 * PI;
        for (int i = -3; i <= 3; i++) {
            vec3 d = on_seam(phi, float(i) / 3.0 * 0.8 * overlap());
            vec3 r = log((lens(d, true, 2.0) + 0.024) / (lens(d, false, 2.0) + 0.024));
            // Un objet proche n'est pas au même endroit des deux côtés : écart énorme, ignoré.
            float gap = (r.r + r.g + r.b) / 3.0 / 0.4;
            gap *= gap;
            float w = weight / (1.0 + gap * gap);
            sum += w * r;
            trusted += w;
            total += weight;
        }
    }
    o_ratio = vec4(sum / (trusted + 0.045 * total), 1.0);
}
