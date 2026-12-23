// Ce que chaque objectif voit le long de la jonction, teinte corrigée : six lignes pour l'avant,
// puis six pour l'arrière, espacées de 8 pixels.

out vec4 o_color;
uniform sampler2D u_ratio;
uniform float u_columns;

void main() {
    float turn = gl_FragCoord.x / u_columns;
    float row = floor(gl_FragCoord.y);
    bool front = row < 6.0;
    float offset = (mod(row, 6.0) - 2.5) * 8.0;
    vec3 half_gap = 0.5 * textureLod(u_ratio, vec2(turn, 0.5), 0.0).rgb;
    vec3 c = lens(on_seam(turn * 2.0 * PI, offset), front, 2.0);
    o_color = vec4(c * exp(front ? -half_gap : half_gap), 1.0);
}
