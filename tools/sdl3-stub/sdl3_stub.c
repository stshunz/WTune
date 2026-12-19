/* Una SDL3 de mentira para las pruebas de WTune.
 *
 * Hace lo justo para que el reproductor arranque sin pantalla ni tarjeta de
 * sonido, y de paso COMPRUEBA como se la usa y apunta lo que recibe:
 *
 *   WTUNE_STUB_REPORT=fichero   resumen al cerrar (clave=valor por linea)
 *   WTUNE_STUB_AUDIO=fichero    todo el sonido que se le ha dado, en crudo
 *   WTUNE_STUB_PPM=fichero      la ultima pantalla, como imagen PPM
 *   WTUNE_STUB_PAD="40:0,90:10" guion del mando: sondeo:boton[+boton]
 *                               ("60-200:12" lo deja apretado del 60 al 200)
 *   WTUNE_STUB_QUIT_AFTER=n     pide cerrar al sondeo n
 *   WTUNE_STUB_WINDOW=AxB       tamano de la ventana (1280x720)
 *   WTUNE_STUB_SPEED=x          a que velocidad se «oye» el sonido (1 = real)
 *   WTUNE_STUB_NO_PAD=1         sin mando conectado
 *
 * Un «sondeo» es una vuelta del programa (una llamada a SDL_GetKeyboardState).
 * Cualquier uso raro cuenta como fallo y sale en el resumen. */
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef struct { int x, y, w, h; } Rect;
typedef struct { float x, y, w, h; } FRect;
typedef struct { uint32_t format; int channels; int freq; } AudioSpec;

static struct {
   int init, quit, fallos;
   uint32_t init_flags;
   uint64_t win_flags;
   int win_w, win_h, ventanas, renders, texturas_vivas;
   int tex_w, tex_h, updates, presents, vsync;
   float dst_x, dst_y, dst_w, dst_h;
   uint32_t *px;
   int audio_abierto, audio_freq, audio_channels, clears, resumes;
   uint32_t audio_format;
   long audio_bytes, audio_puts;
   double cola, ultimo_drenaje, velocidad;
   long sondeos, quit_after;
   int quit_dado, mando_abierto, mandos_abiertos;
   FILE *audio_f;
} S;

static int ventana_marca, render_marca, textura_marca, flujo_marca, mando_marca;

static void fallo(const char *que, const char *detalle)
{
   S.fallos++;
   fprintf(stderr, "[stub] FALLO: %s (%s)\n", que, detalle);
}

static double ahora(void)
{
   struct timespec t;
   clock_gettime(CLOCK_MONOTONIC, &t);
   return t.tv_sec + t.tv_nsec / 1e9;
}

static void informe(void)
{
   const char *r = getenv("WTUNE_STUB_REPORT");
   const char *ppm = getenv("WTUNE_STUB_PPM");
   FILE *f;
   if (ppm && S.px && (f = fopen(ppm, "wb")))
   {
      int i;
      fprintf(f, "P6\n%d %d\n255\n", S.tex_w, S.tex_h);
      for (i = 0; i < S.tex_w * S.tex_h; i++)
      {
         unsigned char c[3] = { (S.px[i] >> 16) & 255, (S.px[i] >> 8) & 255, S.px[i] & 255 };
         fwrite(c, 1, 3, f);
      }
      fclose(f);
   }
   if (S.audio_f) { fclose(S.audio_f); S.audio_f = NULL; }
   if (!r || !(f = fopen(r, "w"))) return;
   fprintf(f, "fallos=%d\ninit=%d\nquit=%d\ninit_flags=0x%x\nwin_flags=0x%llx\n", S.fallos, S.init, S.quit,
         S.init_flags, (unsigned long long)S.win_flags);
   fprintf(f, "ventana=%dx%d\ntextura=%dx%d\ndestino=%.0f,%.0f,%.0f,%.0f\n", S.win_w, S.win_h, S.tex_w, S.tex_h,
         S.dst_x, S.dst_y, S.dst_w, S.dst_h);
   fprintf(f, "updates=%d\npresents=%d\nvsync=%d\ntexturas_vivas=%d\n", S.updates, S.presents, S.vsync, S.texturas_vivas);
   fprintf(f, "audio_formato=0x%04x\naudio_canales=%d\naudio_freq=%d\naudio_bytes=%ld\naudio_puts=%ld\naudio_clears=%d\naudio_resumes=%d\n",
         S.audio_format, S.audio_channels, S.audio_freq, S.audio_bytes, S.audio_puts, S.clears, S.resumes);
   fprintf(f, "sondeos=%ld\nmandos_abiertos=%d\nmando_abierto_al_final=%d\naudio_abierto_al_final=%d\n", S.sondeos,
         S.mandos_abiertos, S.mando_abierto, S.audio_abierto);
   fclose(f);
}

bool SDL_Init(uint32_t flags)
{
   const char *v;
   S.init++;
   S.init_flags = flags;
   if (!(flags & 0x20)) fallo("SDL_Init sin video", "falta 0x20");
   if (!(flags & 0x10)) fallo("SDL_Init sin sonido", "falta 0x10");
   if (!(flags & 0x2000)) fallo("SDL_Init sin mandos", "falta 0x2000");
   S.win_w = 1280; S.win_h = 720;
   if ((v = getenv("WTUNE_STUB_WINDOW"))) sscanf(v, "%dx%d", &S.win_w, &S.win_h);
   S.velocidad = (v = getenv("WTUNE_STUB_SPEED")) ? atof(v) : 1.0;
   S.quit_after = (v = getenv("WTUNE_STUB_QUIT_AFTER")) ? atol(v) : 0;
   if ((v = getenv("WTUNE_STUB_AUDIO"))) S.audio_f = fopen(v, "wb");
   return true;
}
void SDL_Quit(void)
{
   S.quit++;
   if (S.texturas_vivas) fallo("se cierra con texturas vivas", "falta SDL_DestroyTexture");
   if (S.audio_abierto) fallo("se cierra con el sonido abierto", "falta SDL_DestroyAudioStream");
   informe();
}
const char *SDL_GetError(void) { return "error de la SDL de pruebas"; }
int SDL_GetVersion(void) { return 3002000; }
void SDL_free(void *p) { free(p); }

void *SDL_CreateWindow(const char *t, int w, int h, uint64_t flags)
{
   if (!t || !*t) fallo("ventana sin titulo", "titulo vacio");
   if (w <= 0 || h <= 0) fallo("ventana con tamano invalido", "w o h <= 0");
   S.ventanas++;
   S.win_flags = flags;
   return &ventana_marca;
}
bool SDL_SetWindowFullscreen(void *w, bool on){
   if (w != &ventana_marca) return false;
   S.win_flags = (S.win_flags & ~1ULL) | (on ? 1 : 0);
   return true;
}
bool SDL_SetWindowMinimumSize(void *w,int x,int y){return w==&ventana_marca && x>0 && y>0;}
void SDL_DestroyWindow(void *w) { if (w != &ventana_marca) fallo("se destruye una ventana que no es", "asa"); S.ventanas--; }
bool SDL_GetWindowSizeInPixels(void *w, int *pw, int *ph)
{
   if (w != &ventana_marca) { fallo("tamano de una ventana que no es", "asa"); return false; }
   *pw = S.win_w; *ph = S.win_h;
   return true;
}
void *SDL_CreateRenderer(void *w, const char *n)
{
   (void)n;
   if (w != &ventana_marca) fallo("render sin ventana", "asa");
   S.renders++;
   return &render_marca;
}
void SDL_DestroyRenderer(void *r)
{
   if (r != &render_marca) fallo("se destruye un render que no es", "asa");
   if (S.texturas_vivas) fallo("se destruye el render con texturas vivas", "orden");
   S.renders--;
}
const char *SDL_GetRendererName(void *r) { (void)r; return "pruebas"; }
bool SDL_SetRenderVSync(void *r, int v) { (void)r; S.vsync = v; return true; }
bool SDL_SetRenderDrawColor(void *r, uint8_t a, uint8_t b, uint8_t c, uint8_t d) { (void)r; (void)a; (void)b; (void)c; (void)d; return true; }
bool SDL_RenderClear(void *r) { (void)r; return true; }
bool SDL_RenderTexture(void *r, void *t, const FRect *src, const FRect *dst)
{
   (void)r;
   if (t != &textura_marca || !S.px) { fallo("se dibuja una textura que no existe", "asa"); return false; }
   if (!src || !dst) { fallo("SDL_RenderTexture sin rectangulos", "NULL"); return false; }
   if (src->w > S.tex_w || src->h > S.tex_h) fallo("origen mayor que la textura", "src");
   if (dst->x < 0 || dst->y < 0 || dst->x + dst->w > S.win_w || dst->y + dst->h > S.win_h)
      fallo("destino fuera de la ventana", "dst");
   S.dst_x = dst->x; S.dst_y = dst->y; S.dst_w = dst->w; S.dst_h = dst->h;
   return true;
}
bool SDL_RenderPresent(void *r) { (void)r; S.presents++; return true; }

void *SDL_CreateTexture(void *r, uint32_t fmt, int acceso, int w, int h)
{
   (void)r;
   if (fmt != 0x16362004u) fallo("la textura no es ARGB8888", "formato");
   if (acceso != 1) fallo("la textura deberia ser STREAMING", "acceso");
   if (w <= 0 || h <= 0 || w > 8192 || h > 8192) { fallo("textura con tamano fuera de rango", "w/h"); return NULL; }
   if (S.texturas_vivas) fallo("se crea otra textura sin destruir la anterior", "fuga");
   S.texturas_vivas++;
   S.tex_w = w; S.tex_h = h;
   free(S.px);
   S.px = calloc((size_t)w * h, 4);
   return &textura_marca;
}
void SDL_DestroyTexture(void *t) { if (t != &textura_marca) fallo("se destruye una textura que no es", "asa"); S.texturas_vivas--; }
bool SDL_UpdateTexture(void *t, const Rect *rect, const void *px, int pitch)
{
   int y;
   if (t != &textura_marca || !S.px) { fallo("update de una textura que no existe", "asa"); return false; }
   if (!px || !rect) { fallo("update sin datos", "NULL"); return false; }
   if (rect->x || rect->y || rect->w != S.tex_w || rect->h != S.tex_h) { fallo("el update no es de la textura entera", "rect"); return false; }
   if (pitch < S.tex_w * 4) { fallo("pitch menor que la fila", "pitch"); return false; }
   for (y = 0; y < S.tex_h; y++)
      memcpy(S.px + (size_t)y * S.tex_w, (const char *)px + (size_t)y * pitch, (size_t)S.tex_w * 4);
   S.updates++;
   return true;
}
bool SDL_SetTextureScaleMode(void *t, int m) { (void)t; if (m != 0 && m != 1) fallo("modo de escalado invalido", "m"); return true; }

bool SDL_PollEvent(void *ev)
{
   static int toggle,drop;
   // poll:kind:x:y (d=down, m=motion, u=up, r=right, w=wheel)
   static const char *mouse;
   static int ready;
   if(!ready){mouse=getenv("WTUNE_STUB_MOUSE");ready=1;}
   if(mouse && *mouse){
      int tick,n;char kind;float x,y;
      if(sscanf(mouse,"%d:%c:%f:%f%n",&tick,&kind,&x,&y,&n)==4 && S.sondeos>=tick){
         mouse+=n;if(*mouse==',')mouse++;
         memset(ev,0,128);
         *(uint32_t*)ev=kind=='w'?0x403:kind=='u'?0x402:kind=='m'?0x400:0x401;
         ((unsigned char*)ev)[24]=kind=='r'?3:1;
         if(kind=='w')memcpy((char*)ev+28,&y,4);
         else{memcpy((char*)ev+28,&x,4);memcpy((char*)ev+32,&y,4);}
         return true;
      }
   }
   if(S.sondeos==10 && !toggle && getenv("WTUNE_STUB_F11")){
      toggle=1;memset(ev,0,128);*(uint32_t*)ev=0x300;((uint32_t*)ev)[6]=68;return true;
   }
   if(S.sondeos>=20 && drop<4 && getenv("WTUNE_STUB_DROP")){
      struct de {uint32_t type,res; uint64_t time;uint32_t id;float x,y;const char *source,*data;} d={0};
      if(drop==0)d.type=0x1002;
      if(drop==1){d.type=0x1000;d.data=getenv("WTUNE_STUB_DROP");}
      if(drop==2 && !getenv("WTUNE_STUB_DROP2"))drop++;
      if(drop==2){d.type=0x1000;d.data=getenv("WTUNE_STUB_DROP2");}
      if(drop==3)d.type=0x1003;
      drop++;memset(ev,0,128);memcpy(ev,&d,sizeof d);return true;
   }
   if (S.quit_after && S.sondeos >= S.quit_after && !S.quit_dado)
   {
      S.quit_dado = 1;
      memset(ev, 0, 128);
      *(uint32_t *)ev = 0x100;
      return true;
   }
   return false;
}
const bool *SDL_GetKeyboardState(int *n)
{
   static bool teclas[512];
   S.sondeos++;
   if (n) *n = 512;
   return teclas;
}

static void drenar(void)
{
   double t = ahora();
   if (S.ultimo_drenaje > 0)
      S.cola -= (t - S.ultimo_drenaje) * 44100.0 * 4.0 * S.velocidad;
   if (S.cola < 0) S.cola = 0;
   S.ultimo_drenaje = t;
}
void *SDL_OpenAudioDeviceStream(uint32_t dev, const AudioSpec *spec, const void *cb, void *ud)
{
   (void)ud;
   if (!spec) { fallo("sonido sin especificacion", "NULL"); return NULL; }
   if (cb) fallo("no se esperaba una funcion de retorno", "cb");
   if (dev != 0xFFFFFFFFu) fallo("dispositivo de sonido inesperado", "dev");
   if (spec->format != 0x8010) fallo("el sonido no es S16", "formato");
   if (spec->channels != 2) fallo("el sonido no es estereo", "canales");
   if (S.audio_abierto) fallo("se abre el sonido dos veces", "fuga");
   S.audio_abierto = 1;
   S.audio_format = spec->format; S.audio_channels = spec->channels; S.audio_freq = spec->freq;
   return &flujo_marca;
}
void SDL_DestroyAudioStream(void *s) { if (s != &flujo_marca) fallo("se cierra un flujo que no es", "asa"); S.audio_abierto = 0; }
bool SDL_PutAudioStreamData(void *s, const void *buf, int len)
{
   if (s != &flujo_marca) { fallo("sonido a un flujo que no es", "asa"); return false; }
   if (!buf || len <= 0) { fallo("lote de sonido vacio", "buf/len"); return false; }
   if (len % 4) fallo("lote de sonido que no es multiplo de 4 bytes", "len");
   drenar();
   S.cola += len;
   /* Mas de medio segundo encolado es un reproductor que no mira la cola. */
   if (S.cola > 44100 * 4 / 2) fallo("mas de medio segundo de sonido encolado", "cola");
   S.audio_bytes += len;
   S.audio_puts++;
   if (S.audio_f) fwrite(buf, 1, (size_t)len, S.audio_f);
   return true;
}
int SDL_GetAudioStreamQueued(void *s) { (void)s; drenar(); return (int)S.cola; }
bool SDL_ClearAudioStream(void *s) { (void)s; S.cola = 0; S.clears++; return true; }
bool SDL_ResumeAudioStreamDevice(void *s) { (void)s; S.resumes++; return true; }
bool SDL_PauseAudioStreamDevice(void *s) { (void)s; return true; }

uint32_t *SDL_GetGamepads(int *n)
{
   uint32_t *v = malloc(sizeof(uint32_t) * 1);
   int hay = getenv("WTUNE_STUB_NO_PAD") ? 0 : 1;
   v[0] = 7;
   if (n) *n = hay;
   return v;
}
void *SDL_OpenGamepad(uint32_t id)
{
   if (id != 7) { fallo("se abre un mando que no existe", "id"); return NULL; }
   if (S.mando_abierto) fallo("se abre el mando dos veces", "fuga");
   S.mando_abierto = 1;
   S.mandos_abiertos++;
   return &mando_marca;
}
void SDL_CloseGamepad(void *g) { if (g != &mando_marca) fallo("se cierra un mando que no es", "asa"); S.mando_abierto = 0; }
const char *SDL_GetGamepadName(void *g) { (void)g; return "Mando de pruebas"; }

#define MAX_PAD 64
static struct { long desde, hasta; unsigned mascara; } guion[MAX_PAD];
static int guion_n = -1;
static void cargar_guion(void)
{
   const char *p = getenv("WTUNE_STUB_PAD");
   guion_n = 0;
   while (p && *p && guion_n < MAX_PAD)
   {
      const char *dos = strchr(p, ':');
      const char *fin = strchr(p, ',');
      const char *raya = strchr(p, '-');
      const char *b;
      if (!dos) break;
      guion[guion_n].desde = atol(p);
      guion[guion_n].hasta = (raya && raya < dos) ? atol(raya + 1) : guion[guion_n].desde + 3;
      guion[guion_n].mascara = 0;
      for (b = dos + 1; b && *b && (!fin || b < fin); )
      {
         int n = atoi(b);
         if (n >= 0 && n < 32) guion[guion_n].mascara |= 1u << n;
         b = strchr(b, '+');
         if (b && fin && b > fin) break;
         if (b) b++;
      }
      guion_n++;
      p = fin ? fin + 1 : NULL;
   }
}
bool SDL_GetGamepadButton(void *g, int b)
{
   int i;
   if (g != &mando_marca) { fallo("boton de un mando que no es", "asa"); return false; }
   if (guion_n < 0) cargar_guion();
   for (i = 0; i < guion_n; i++)
      if (S.sondeos >= guion[i].desde && S.sondeos < guion[i].hasta && (guion[i].mascara & (1u << b)))
         return true;
   return false;
}
int16_t SDL_GetGamepadAxis(void *g, int a) { (void)g; (void)a; return 0; }
int SDL_AddGamepadMappingsFromFile(const char *f) { (void)f; return 0; }

void SDL_DelayNS(uint64_t ns)
{
   struct timespec t;
   /* Las esperas se acortan igual que se acelera el sonido. */
   double s = ns / 1e9 / (S.velocidad > 0 ? S.velocidad : 1.0);
   t.tv_sec = (time_t)s;
   t.tv_nsec = (long)((s - (double)t.tv_sec) * 1e9);
   nanosleep(&t, NULL);
}
