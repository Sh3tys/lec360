// Vue recadrée ou image 360 entière.

in vec2 v_pos; // -1 à 1 sur le grand côté, y vers le bas
out vec4 o_color;
uniform sampler2D u_ratio;
uniform sampler2D u_weld; // le long de la jonction : écart de couleur, glissement en tours
uniform float u_joined;   // jonction effacée, de 0 à 1
uniform mat3 u_cam_from_view;
uniform bool u_equirect;
uniform float u_rho;     // rayon au bord du grand côté
uniform float u_retreat; // 0 : plate ; 1 : stéréographique ; au-delà : poisson

// Degrés sur lesquels s'estompent, en s'éloignant de la jonction :
const float FADE = 40.0;  // la correction de teinte
const float MELT = 27.0;  // l'écart de couleur qui reste
const float SLIDE = 30.0; // le glissement des contours
// Une fois les contours réunis, demi-largeur du passage d'un objectif à l'autre, en pixels.
const float JOINED = 12.0;

vec3 view_ray() {
    if (u_equirect) {
        vec2 a = v_pos * vec2(PI, PI);
        return vec3(sin(a.x) * cos(a.y), sin(a.y), cos(a.x) * cos(a.y));
    }
    // Point de vue reculé de u_retreat derrière le centre de la sphère.
    vec2 r = v_pos * u_rho;
    float n = u_retreat + 1.0;
    float k = dot(r, r) / (n * n);
    float c = (sqrt(1.0 + k * (1.0 - u_retreat * u_retreat)) - k * u_retreat) / (1.0 + k);
    return vec3(r * (u_retreat + c) / n, c);
}

// Finesse à lire dans la vidéo. u_lod vaut pour le centre ; ailleurs la projection agrandit ou
// resserre, et pas autant dans les deux sens.
float level(float ahead) {
    if (u_equirect) return max(u_lod, 0.0);
    float n = u_retreat + 1.0, depth = u_retreat + ahead;
    float around = n / depth, outward = n * (u_retreat * ahead + 1.0) / (depth * depth);
    return max(u_lod - log2(max(min(around, outward), 1e-3)), 0.0);
}

// Fait glisser une direction le long de la jonction.
vec3 slid(vec3 d, float angle) {
    float s = sin(angle), c = cos(angle);
    return vec3(c * d.x - s * d.y, s * d.x + c * d.y, d.z);
}

void main() {
    vec3 ray = view_ray(), d = normalize(u_cam_from_view * ray);
    float lod = level(ray.z);
    // Distance à la jonction, en pixels de la source puis en degrés.
    float a = atan(d.z / max(max(abs(d.x), abs(d.y)), 1e-6)) * 4.0 / PI * u_half;
    float off = degrees(asin(min(abs(d.z), 1.0)));

    vec3 half_gap = vec3(0.0), half_step = vec3(0.0);
    float slide = 0.0;
    if (off < FADE) {
        vec2 at = vec2(atan(d.y, d.x) / (2.0 * PI), 0.5);
        half_gap = 0.5 * textureLod(u_ratio, at, 0.0).rgb * smoothstep(0.0, 1.0, 1.0 - off / FADE);
        if (u_joined > 0.0) {
            slide = PI * u_joined * textureLod(u_weld, at, 0.0).a * smoothstep(0.0, 1.0, 1.0 - off / SLIDE);
            // De plus en plus étalé le long de la jonction à mesure qu'on s'en éloigne.
            float spread = clamp(log2(max(abs(a), 1.0) * 0.5), 0.0, 6.0);
            half_step = 0.5 * u_joined * textureLod(u_weld, at, spread).rgb * smoothstep(0.0, 1.0, 1.0 - off / MELT);
        }
    }

    float band = mix(overlap(), JOINED, u_joined);
    float w = smoothstep(-band, band, a);
    vec3 c = vec3(0.0);
    if (w > 0.0) c += w * (lens(slid(d, slide), true, lod) * exp(-half_gap) - half_step);
    if (w < 1.0) c += (1.0 - w) * (lens(slid(d, -slide), false, lod) * exp(half_gap) + half_step);
    o_color = vec4(c, 1.0);
}
