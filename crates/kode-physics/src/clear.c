/* SPDX-License-Identifier: GPL-3.0-or-later */
/*
 * The bodies that are known not to touch are not looked at.
 *
 * A piece as it is printed is hundreds of convex ones for MuJoCo, and two that
 * turn one in the other without touching, as an arm's turntable in its base,
 * took it half a millisecond of each half millisecond to find nothing. Here,
 * for each two bodies, every pair of pieces that are near has a plane found
 * between them, and how far they are from it says how much the two bodies may
 * move before they could touch. For as long as they have not moved so much,
 * they are left out of that step's search; when it is not known, they are not.
 * So what MuJoCo finds is the same, to the last bit.
 */
#include <math.h>
#include <mujoco/mujoco.h>
#include <stdlib.h>
#include <string.h>

/* Metres. What is nearer than this is on the list of what may touch. */
#define NEAR 1.5e-3
/* What is taken off for what rounds: corners are kept as floats. */
#define ROUNDS 1e-6
/* Two bodies that could not be told apart are looked at again after so many steps. */
#define AGAIN 20
/* Fewer pairs of pieces than this are MuJoCo's: it is as quick. */
#define WORTH 200
#define LEAF 4

/* A convex piece's corners, and the box around them, in its body's own frame. */
typedef struct {
  int geom, n;
  float* at; /* all x, all y and all z */
  double low[3], high[3];
} piece_t;

/* A box around some of a body's pieces: its two halves, or the pieces themselves. */
typedef struct {
  double low[3], high[3];
  int from, n, left, right; /* n is 0 when it has halves */
} box_t;

typedef struct {
  int n, boxes;
  piece_t* piece;
  box_t* box;
  double far; /* of any corner from the body's origin */
} solid_t;

/* Two pieces that are near, and which way the plane between them faces, as the first's body has it. */
typedef struct {
  int a, b;
  double way[3];
} near_t;

typedef struct {
  int a, b, n, room, wait;
  near_t* near;
  double margin;
  double gap, moved; /* they were at least this far apart, and have moved at most this since */
  double since;      /* …and since the list was made */
} pair_t;

typedef struct {
  solid_t* solid;
  pair_t* pair;
  int bodies, pairs, was_n, known;
  int* kept;      /* MuJoCo's own list, during a step */
  int *was, *now; /* the scene's own pairs of bodies to leave out, and those with these */
  double *qpos, *xpos; /* as the last step left them */
} kp_clear_t;

static void grow(double low[3], double high[3], const double at[3]) {
  for (int k = 0; k < 3; k++) {
    low[k] = mju_min(low[k], at[k]);
    high[k] = mju_max(high[k], at[k]);
  }
}

static void nowhere(double low[3], double high[3]) {
  for (int k = 0; k < 3; k++) low[k] = INFINITY, high[k] = -INFINITY;
}

static int collides(const mjModel* m, int i) { return m->geom_contype[i] || m->geom_conaffinity[i]; }

static int boxed(solid_t* s, int from, int n) {
  int me = s->boxes++;
  box_t b = {.from = from, .n = n};
  nowhere(b.low, b.high);
  for (int i = from; i < from + n; i++) grow(b.low, b.high, s->piece[i].low), grow(b.low, b.high, s->piece[i].high);
  if (n > LEAF) {
    int by = 0;
    for (int k = 1; k < 3; k++)
      if (b.high[k] - b.low[k] > b.high[by] - b.low[by]) by = k;
    /* In halves, by the middle one along the longest side. */
    int lo = from, hi = from + n - 1, half = from + n / 2;
    while (lo < hi) {
      const double mid = s->piece[half].low[by] + s->piece[half].high[by];
      int i = lo, j = hi;
      while (i <= j) {
        while (s->piece[i].low[by] + s->piece[i].high[by] < mid) i++;
        while (s->piece[j].low[by] + s->piece[j].high[by] > mid) j--;
        if (i <= j) {
          piece_t t = s->piece[i];
          s->piece[i++] = s->piece[j], s->piece[j--] = t;
        }
      }
      if (j < half) lo = i;
      if (i > half) hi = j;
    }
    b.n = 0;
    b.left = boxed(s, from, n / 2);
    b.right = boxed(s, half, n - n / 2);
  }
  s->box[me] = b;
  return me;
}

/* Body @body's pieces; none when one of them is neither a mesh nor a box. */
static void solid(const mjModel* m, int body, solid_t* s) {
  const int first = m->body_geomadr[body], all = m->body_geomnum[body];
  for (int i = first; i < first + all; i++)
    if (collides(m, i)) {
      if (m->geom_type[i] != mjGEOM_MESH && m->geom_type[i] != mjGEOM_BOX) return;
      s->n++;
    }
  if (!s->n) return;
  s->piece = calloc(s->n, sizeof *s->piece);
  s->box = calloc(2 * s->n, sizeof *s->box);
  piece_t* p = s->piece;
  for (int i = first; i < first + all; i++) {
    if (!collides(m, i)) continue;
    const int mesh = m->geom_type[i] == mjGEOM_MESH ? m->geom_dataid[i] : -1;
    const float* vert = mesh < 0 ? NULL : m->mesh_vert + 3 * m->mesh_vertadr[mesh];
    p->geom = i, p->n = mesh < 0 ? 8 : m->mesh_vertnum[mesh];
    p->at = malloc(3 * p->n * sizeof *p->at);
    nowhere(p->low, p->high);
    for (int v = 0; v < p->n; v++) {
      mjtNum at[3];
      for (int k = 0; k < 3; k++) at[k] = vert ? vert[3 * v + k] : (v >> k & 1 ? 1 : -1) * m->geom_size[3 * i + k];
      mju_rotVecQuat(at, at, m->geom_quat + 4 * i);
      mju_addTo3(at, m->geom_pos + 3 * i);
      for (int k = 0; k < 3; k++) p->at[k * p->n + v] = (float)at[k];
      grow(p->low, p->high, at);
      s->far = mju_max(s->far, mju_norm3(at));
    }
    p++;
  }
  boxed(s, 0, s->n);
}

void kp_clear_free(kp_clear_t* c) {
  if (!c) return;
  for (int b = 0; b < c->bodies; b++) {
    for (int i = 0; i < c->solid[b].n && c->solid[b].piece; i++) free(c->solid[b].piece[i].at);
    free(c->solid[b].piece), free(c->solid[b].box);
  }
  for (int i = 0; i < c->pairs; i++) free(c->pair[i].near);
  free(c->solid), free(c->pair), free(c->was), free(c->now), free(c->qpos), free(c->xpos), free(c);
}

/* For a scene whose pieces do not change. NULL: there is nothing in it that this helps. */
kp_clear_t* kp_clear_new(const mjModel* m) {
  if (m->opt.integrator == mjINT_RK4) return NULL; /* it looks at four places a step */
  const int n = (int)m->nbody;
  kp_clear_t* c = calloc(1, sizeof *c);
  c->bodies = n;
  c->solid = calloc(n, sizeof *c->solid);
  c->pair = calloc((size_t)n * n / 2 + 1, sizeof *c->pair);
  for (int b = 0; b < n; b++) solid(m, b, c->solid + b);
  const int parents = !(m->opt.disableflags & mjDSBL_FILTERPARENT);
  for (int a = 0; a < n; a++)
    for (int b = a + 1; b < n; b++) {
      /* These MuJoCo leaves out by itself. */
      const int wa = m->body_weldid[a], wb = m->body_weldid[b];
      const int pa = m->body_weldid[m->body_parentid[wa]], pb = m->body_weldid[m->body_parentid[wb]];
      if (wa == wb || (parents && wa && wb && (wa == pb || wb == pa))) continue;
      if (!c->solid[a].piece || !c->solid[b].piece || (double)c->solid[a].n * c->solid[b].n < WORTH) continue;
      c->pair[c->pairs++] = (pair_t){.a = a, .b = b, .margin = m->body_margin[a] + m->body_margin[b]};
    }
  if (!c->pairs) return kp_clear_free(c), NULL;
  c->was = m->exclude_signature, c->was_n = (int)m->nexclude;
  c->now = malloc((c->was_n + c->pairs) * sizeof *c->now);
  int* kept = malloc((c->was_n + 1) * sizeof *kept);
  memcpy(kept, c->was, c->was_n * sizeof *kept);
  c->was = kept;
  c->qpos = malloc(m->nq * sizeof *c->qpos);
  c->xpos = malloc(3 * n * sizeof *c->xpos);
  return c;
}

/* Body b as body a has it. */
typedef struct {
  mjtNum at[3], turn[9];
} seen_t;

static void sees(const mjData* d, int a, int b, seen_t* s) {
  mjtNum to[3];
  mju_sub3(to, d->xpos + 3 * b, d->xpos + 3 * a);
  mju_mulMatTVec3(s->at, d->xmat + 9 * a, to);
  mju_mulMatTMat(s->turn, d->xmat + 9 * a, d->xmat + 9 * b, 3, 3, 3);
}

/* How far a piece reaches along a way. */
static double reach(const piece_t* p, const double way[3]) {
  const float x = (float)way[0], y = (float)way[1], z = (float)way[2];
  const float *px = p->at, *py = px + p->n, *pz = py + p->n;
  float most = -INFINITY;
  for (int i = 0; i < p->n; i++) {
    const float on = x * px[i] + y * py[i] + z * pz[i];
    most = on > most ? on : most;
  }
  return most;
}

/* How far apart the two are along its way. */
static double apart(const kp_clear_t* c, const pair_t* p, const near_t* n, const seen_t* s) {
  mjtNum back[3];
  mju_mulMatTVec3(back, s->turn, n->way);
  mju_scl3(back, back, -1);
  return mju_dot3(n->way, s->at) - reach(c->solid[p->b].piece + n->b, back) - reach(c->solid[p->a].piece + n->a, n->way);
}

/* The way from one to the other where they are nearest. */
static void find(const mjModel* m, mjData* d, const kp_clear_t* c, const pair_t* p, near_t* n) {
  mjtNum way[3], line[6];
  const mjtNum far = mj_geomDistance(m, d, c->solid[p->a].piece[n->a].geom, c->solid[p->b].piece[n->b].geom, 1, line);
  mju_sub3(way, line + 3, line);
  if (far <= 0 || mju_normalize3(way) < mjMINVAL) return;
  mju_mulMatTVec3(n->way, d->xmat + 9 * p->a, way);
}

/* Each piece of a's that is near @piece of b's, whose box as a has it is this. */
static void gather(const kp_clear_t* c, const mjModel* m, pair_t* p, int in, int piece, const double low[3], const double high[3]) {
  const solid_t* s = c->solid + p->a;
  const box_t* b = s->box + in;
  for (int k = 0; k < 3; k++)
    if (b->low[k] > high[k] || b->high[k] < low[k]) return;
  if (!b->n) {
    gather(c, m, p, b->left, piece, low, high);
    gather(c, m, p, b->right, piece, low, high);
    return;
  }
  const int j = c->solid[p->b].piece[piece].geom;
  for (int i = b->from; i < b->from + b->n; i++) {
    const piece_t* q = s->piece + i;
    if (q->low[0] > high[0] || q->high[0] < low[0] || q->low[1] > high[1] || q->high[1] < low[1] ||
        q->low[2] > high[2] || q->high[2] < low[2])
      continue;
    if (!((m->geom_contype[q->geom] & m->geom_conaffinity[j]) || (m->geom_contype[j] & m->geom_conaffinity[q->geom]))) continue;
    if (p->n == p->room) p->near = realloc(p->near, (p->room = 2 * p->room + 64) * sizeof *p->near);
    near_t* n = p->near + p->n++;
    *n = (near_t){.a = i, .b = piece};
    double most = 0;
    for (int k = 0; k < 3; k++) n->way[k] = (low[k] + high[k] - q->low[k] - q->high[k]) / 2, most = mju_max(most, mju_abs(n->way[k]));
    if (most == 0) n->way[0] = 1;
    mju_normalize3(n->way);
  }
}

static void list(const kp_clear_t* c, const mjModel* m, pair_t* p, const seen_t* s) {
  const solid_t* b = c->solid + p->b;
  p->n = 0, p->since = 0;
  for (int i = 0; i < b->n; i++) {
    const piece_t* q = b->piece + i;
    double low[3], high[3];
    for (int k = 0; k < 3; k++) {
      double mid = s->at[k], half = NEAR;
      for (int l = 0; l < 3; l++) {
        mid += s->turn[3 * k + l] * (q->low[l] + q->high[l]) / 2;
        half += mju_abs(s->turn[3 * k + l]) * (q->high[l] - q->low[l]) / 2;
      }
      low[k] = mid - half, high[k] = mid + half;
    }
    gather(c, m, p, 0, i, low, high);
  }
}

/* The most that any place of one of the two moves for the other in a step. */
static double goes(const kp_clear_t* c, const mjModel* m, const mjData* d, const pair_t* p) {
  mjtNum va[6], vb[6], to[3], spin[3], turn[3], best = INFINITY;
  mj_objectVelocity(m, d, mjOBJ_XBODY, p->a, va, 0);
  mj_objectVelocity(m, d, mjOBJ_XBODY, p->b, vb, 0);
  mju_sub3(spin, vb, va);
  for (int k = 0; k < 2; k++) {
    /* b's origin, as a goes, and how far b reaches from it; and the other way round. */
    const mjtNum *on = k ? vb : va, *of = k ? va : vb;
    const int from = k ? p->b : p->a, at = k ? p->a : p->b;
    mju_sub3(to, d->xpos + 3 * at, d->xpos + 3 * from);
    mju_cross(turn, on, to);
    for (int l = 0; l < 3; l++) turn[l] = of[3 + l] - on[3 + l] - turn[l];
    best = mju_min(best, mju_norm3(turn) + mju_norm3(spin) * c->solid[at].far);
  }
  /* A bit more, for what goes round while it goes along. */
  return best * m->opt.timestep * 1.05 + ROUNDS;
}

/* How far apart they are at least, now, if it is more than @least. */
static double look(kp_clear_t* c, const mjModel* m, mjData* d, pair_t* p, double least) {
  seen_t s;
  sees(d, p->a, p->b, &s);
  if (p->since > NEAR / 2) list(c, m, p, &s);
  double gap = NEAR - p->since;
  for (int i = 0; i < p->n; i++) {
    near_t* n = p->near + i;
    double is = apart(c, p, n, &s);
    /* It may turn out to be more, by a better plane. */
    if (is < mju_min(gap, 8 * least)) {
      find(m, d, c, p, n);
      is = apart(c, p, n, &s);
    }
    gap = mju_min(gap, is);
    if (gap <= least) return 0;
  }
  return gap;
}

/* Before a step from where the last one left it: how many pairs of bodies it need not look at. */
int kp_clear(kp_clear_t* c, mjModel* m, mjData* d) {
  /* Put somewhere else since: nothing is known of it until it has been looked at whole. */
  const int known = c->known && !memcmp(c->qpos, d->qpos, m->nq * sizeof *c->qpos) &&
                    !memcmp(c->xpos, d->xpos, 3 * c->bodies * sizeof *c->xpos);
  if (!known) {
    for (int i = 0; i < c->pairs; i++) c->pair[i].since = INFINITY, c->pair[i].gap = 0, c->pair[i].wait = 0;
    return 0;
  }
  /* Where each body is, is from before the last step moved it; its speed is the one that it moved at. */
  mj_comVel(m, d);
  int n = 0, k = 0;
  for (int i = 0; i < c->pairs; i++) {
    pair_t* p = c->pair + i;
    const double step = goes(c, m, d, p), least = step + p->margin + ROUNDS;
    if (p->moved + least >= p->gap && (p->wait-- <= 0)) {
      p->gap = look(c, m, d, p, least);
      p->moved = 0;
      p->wait = p->gap > least ? 0 : AGAIN;
    }
    const int clear = p->moved + least < p->gap;
    p->moved += step;
    p->since += step;
    if (!clear) continue;
    const int it = (p->a << 16) + p->b;
    /* In order, with the scene's own. */
    while (k < c->was_n && c->was[k] < it) c->now[n++] = c->was[k++];
    c->now[n++] = it;
  }
  while (k < c->was_n) c->now[n++] = c->was[k++];
  c->kept = m->exclude_signature;
  m->exclude_signature = c->now, m->nexclude = n;
  return n - c->was_n;
}

/* After it. */
void kp_cleared(kp_clear_t* c, mjModel* m, const mjData* d) {
  if (c->kept) m->exclude_signature = c->kept, m->nexclude = c->was_n, c->kept = NULL;
  mju_copy(c->qpos, d->qpos, (int)m->nq);
  mju_copy(c->xpos, d->xpos, 3 * c->bodies);
  c->known = 1;
}
