// Grid A* for the two-layer router (tools/route.py). Build: cc -O2 -shared -fPIC -o astar.so astar.c
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

typedef struct { int32_t f; int32_t i; } item;
static item *heap; static int hn, hcap;
static void push(int32_t f, int32_t i) {
  if (hn == hcap) { hcap = hcap ? hcap * 2 : 1 << 16; heap = realloc(heap, hcap * sizeof(item)); }
  int k = hn++;
  while (k) { int p = (k - 1) / 2; if (heap[p].f <= f) break; heap[k] = heap[p]; k = p; }
  heap[k].f = f; heap[k].i = i;
}
static item pop(void) {
  item top = heap[0], last = heap[--hn]; int k = 0;
  for (;;) { int c = 2 * k + 1; if (c >= hn) break; if (c + 1 < hn && heap[c + 1].f < heap[c].f) c++;
    if (heap[c].f >= last.f) break; heap[k] = heap[c]; k = c; }
  heap[k] = last; return top;
}

static int oct(int dx, int dy) { dx = abs(dx); dy = abs(dy); return dx > dy ? 10 * dx + 4 * dy : 10 * dy + 4 * dx; }

// passable[2*H*W] and viaok[H*W]: 0 = no, 1 = free, more = usable at (value - 1) * 10 extra cost; src/tgt[2*H*W]; tp = target points (x,y pairs), ntp of them.
// Returns path length (cells, target first) written to out, or -1.
int astar(int W, int H, const uint8_t *passable, const uint8_t *viaok, const uint8_t *src, const uint8_t *tgt,
          const int32_t *tp, int ntp, int via_cost, int bpen, int32_t *out, int maxlen) {
  int N = 2 * W * H;
  int32_t *g = malloc(N * sizeof(int32_t)), *from = malloc(N * sizeof(int32_t));
  for (int i = 0; i < N; i++) { g[i] = INT32_MAX; from[i] = -1; }
  hn = 0;
  for (int i = 0; i < N; i++) if (src[i]) {
    int x = i % W, y = (i / W) % H, h = INT32_MAX;
    for (int t = 0; t < ntp; t++) { int d = oct(x - tp[2 * t], y - tp[2 * t + 1]); if (d < h) h = d; }
    g[i] = 0; push(h, i);
  }
  static const int DX[8] = {1, -1, 0, 0, 1, 1, -1, -1}, DY[8] = {0, 0, 1, -1, 1, -1, 1, -1}, C[8] = {10, 10, 10, 10, 14, 14, 14, 14};
  int found = -1;
  while (hn) {
    item it = pop(); int i = it.i;
    int l = i / (W * H), y = (i / W) % H, x = i % W;
    if (tgt[i]) { found = i; break; }
    int gi = g[i];
    for (int d = 0; d < 9; d++) {
      int j, cost;
      if (d < 8) {
        int nx = x + DX[d], ny = y + DY[d];
        if (nx < 0 || ny < 0 || nx >= W || ny >= H) continue;
        j = l * W * H + ny * W + nx;
        if (!passable[j]) continue;
        if (d >= 4) {  // no corner cutting
          if (!passable[l * W * H + y * W + nx] || !passable[l * W * H + ny * W + x]) continue;
        }
        cost = C[d] + (l ? bpen : 0) + 10 * (passable[j] - 1);
      } else {
        if (!viaok[y * W + x]) continue;
        j = (1 - l) * W * H + y * W + x;
        if (!passable[j]) continue;
        cost = via_cost + 100 * (viaok[y * W + x] - 1);
      }
      int ng = gi + cost;
      if (ng < g[j]) {
        g[j] = ng; from[j] = i;
        int jx = j % W, jy = (j / W) % H, h = INT32_MAX;
        for (int t = 0; t < ntp; t++) { int dd = oct(jx - tp[2 * t], jy - tp[2 * t + 1]); if (dd < h) h = dd; }
        push(ng + h, j);
      }
    }
  }
  int n = -1;
  if (found >= 0) { n = 0; for (int i = found; i >= 0 && n < maxlen; i = from[i]) out[n++] = i; }
  free(g); free(from);
  return n;
}
