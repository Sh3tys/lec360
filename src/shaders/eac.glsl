#version 330 core
// Lecture d'une image GoPro MAX : deux pistes empilées de trois faces EAC.
// Repère : x à droite, y vers le bas, z devant l'objectif avant.

const float PI = 3.14159265;

uniform sampler2D u_tex; // RVB, ou plan Y
uniform sampler2D u_cb;
uniform sampler2D u_cr;
uniform bool u_yuv;
uniform vec2 u_size;  // taille de la texture, bande du numéro d'image comprise
uniform float u_side; // largeur d'une face de côté
uniform float u_face; // largeur de la face centrale et hauteur d'une piste
uniform float u_half; // largeur couvrant 45° dans une demi-face de côté
uniform float u_lod;

// Image agrandie : courbe de Catmull-Rom sur 4 x 4 pixels, bien plus nette qu'une moyenne des
// voisins. En 9 lectures : la carte mélange elle-même les deux pixels du milieu.
vec3 enlarged(vec2 px) {
    vec2 i = floor(px - 0.5) + 0.5, f = px - i;
    vec2 near = 1.0 + f * f * (1.5 * f - 2.5);
    vec2 far = f * (0.5 + f * (2.0 - 1.5 * f));
    vec2 at[3] = vec2[](i - 1.0, i + far / (near + far), i + 2.0);
    vec2 w[3] = vec2[](f * (f * (1.0 - 0.5 * f) - 0.5), near + far, f * f * (0.5 * f - 0.5));
    vec3 c = vec3(0.0);
    for (int y = 0; y < 3; y++)
        for (int x = 0; x < 3; x++)
            c += w[x].x * w[y].y * textureLod(u_tex, vec2(at[x].x, at[y].y) / u_size, 0.0).rgb;
    return clamp(c, 0.0, 1.0);
}

// Lumière, ou RVB si l'image n'a qu'un plan. D'un filtre à l'autre sans à-coup pendant un zoom.
vec3 sharp(vec2 px, float lod) {
    float reduced = min(lod * 2.0, 1.0);
    vec3 c = vec3(0.0);
    if (reduced > 0.0) c += reduced * textureLod(u_tex, px / u_size, lod).rgb;
    if (reduced < 1.0) c += (1.0 - reduced) * enlarged(px);
    return c;
}

vec3 texel(vec2 px, float lod) {
    if (!u_yuv) return sharp(px, lod);
    vec2 uv = px / u_size;
    float y = sharp(px, lod).r;
    // La couleur est enregistrée à l'aplomb des colonnes paires.
    vec2 c = uv + vec2(0.5, 0.0) / u_size;
    float b = textureLod(u_cb, c, max(lod - 1.0, 0.0)).r - 128.0 / 255.0;
    float r = textureLod(u_cr, c, max(lod - 1.0, 0.0)).r - 128.0 / 255.0;
    return clamp(vec3(y + 1.5748 * r, y - 0.187324 * b - 0.468124 * r, y + 1.8556 * b), 0.0, 1.0);
}

// Couleur vue dans la direction d par un objectif. Près de la jonction, les deux répondent.
vec3 lens(vec3 d, bool front, float lod) {
    vec3 m = abs(d);
    vec2 t;     // position dans la face, tangente de l'angle
    float cell; // 0, 1, 2 : gauche, centre, droite de la piste
    bool bottom, first = false;
    if (m.z >= m.x && m.z >= m.y) {
        cell = 1.0;
        bottom = d.z < 0.0;
        t = bottom ? -d.yx / m.z : d.xy / m.z;
    } else if (m.x >= m.y) {
        bottom = false;
        cell = d.x > 0.0 ? 2.0 : 0.0;
        t = vec2(d.x > 0.0 ? -d.z : d.z, d.y) / m.x;
        first = front == (d.x > 0.0);
    } else {
        bottom = true;
        cell = d.y > 0.0 ? 0.0 : 2.0;
        t = vec2(d.y > 0.0 ? -d.z : d.z, -d.x) / m.y;
        first = front == (d.y > 0.0);
    }
    t = atan(t) * 4.0 / PI;
    // Marge pour ne pas lire les pixels d'à côté, au plus grossier des deux niveaux mélangés.
    // Au moins 1,5 px : la couleur est enregistrée deux fois moins finement que la lumière.
    float edge = max(0.5 * exp2(ceil(lod)), 1.5);
    vec2 px;
    px.y = clamp((t.y + 1.0) * 0.5 * u_face, edge, u_face - edge) + (bottom ? u_face : 0.0);
    if (cell == 1.0) {
        px.x = u_side + (t.x + 1.0) * 0.5 * u_face;
    } else {
        float x = first ? min((1.0 + t.x) * u_half, u_side * 0.5 - edge)
                        : max(u_side - (1.0 - t.x) * u_half, u_side * 0.5 + edge);
        px.x = x + (cell == 0.0 ? 0.0 : u_side + u_face);
    }
    return texel(px, lod);
}

// Demi-largeur de la bande vue par les deux objectifs, en pixels.
float overlap() { return u_side * 0.5 - u_half; }

// Direction à l'angle phi autour de la jonction, à `offset` pixels d'elle, vers l'avant.
vec3 on_seam(float phi, float offset) {
    vec2 xy = vec2(cos(phi), sin(phi));
    float z = tan(offset / u_half * PI / 4.0) * max(abs(xy.x), abs(xy.y));
    return normalize(vec3(xy, z));
}
