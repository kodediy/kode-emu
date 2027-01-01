/* SPDX-License-Identifier: GPL-3.0-or-later */
/*
 * What lib.rs reads of MuJoCo's structs, whose layout changes with each
 * release: here the headers of the release it links say where things are.
 */
#include <mujoco/mujoco.h>
#include <math.h>
#include <stdio.h>
#include <string.h>

/* MuJoCo says what it has to say on the console alone: on its own it also
 * writes a file in whatever folder the program was started from. And not that
 * a robot put in its scene with the names it has could not be saved again:
 * nothing here saves one, and it was said each time a scene was opened. */
static void says(const mjLogMessage* m) {
  if (m->level < mjLOG_WARNING || strstr(m->subject, "Attaching a spec with an empty prefix")) return;
  fprintf(stderr, "%s: %s%s%s\n", m->level == mjLOG_ERROR ? "ERROR" : "WARNING", m->subject, m->body ? "\n" : "", m->body ? m->body : "");
}

void kp_quiet(void) {
  mju_setLogHandler(says);
}

/* How far the scene reaches to its right as it starts, planes apart. */
static double reaches(const mjModel* m) {
  mjData* d = mj_makeData(m);
  if (!d) return 0;
  mj_forward(m, d);
  double most = 0;
  for (int i = 0; i < m->ngeom; i++) {
    if (m->geom_type[i] == mjGEOM_PLANE || m->geom_type[i] == mjGEOM_HFIELD) continue;
    const mjtNum *box = m->geom_aabb + 6 * i, *R = d->geom_xmat + 9 * i;
    double x = d->geom_xpos[3 * i];
    for (int k = 0; k < 3; k++) x += R[k] * box[k] + mju_abs(R[k]) * box[3 + k];
    most = mju_max(most, x);
  }
  mj_deleteData(d);
  return most;
}

static int put_box(mjSpec* s, const char* name, double x, double y, double z, double w, double d, double h) {
  mjsGeom* g = mjs_addGeom(mjs_findBody(s, "world"), NULL);
  if (!g || mjs_setName(g->element, name)) return 0;
  g->type = mjGEOM_BOX;
  g->pos[0] = x, g->pos[1] = y, g->pos[2] = z;
  g->size[0] = w / 2, g->size[1] = d / 2, g->size[2] = h / 2;
  g->group = 4; /* what a page draws with its own model */
  return 1;
}

/*
 * The scene, with the Kode Dot and its Maker module on the table to the right
 * of it, for things to bump into. `at` is where the middle of the Dot's screen
 * is, on the table; not a number when the scene says it itself, with a site
 * called kode:dot on what carries it. Their sizes are their models' (web/models), in metres.
 */
mjModel* kp_load(const char* path, double at[2], char* err, int err_len) {
  mjSpec* s = mj_parseXML(path, NULL, err, err_len);
  if (!s) return NULL;
  mjModel* m = mj_compile(s, NULL);
  if (m && mj_name2id(m, mjOBJ_SITE, "kode:dot") >= 0) {
    at[0] = at[1] = NAN;
  } else if (m) {
    at[0] = reaches(m) + 0.065, at[1] = -0.02;
    mj_deleteModel(m);
    m = NULL;
    if (put_box(s, "kode:dot", at[0], at[1] - 0.0112, 0.01075, 0.0466, 0.077, 0.0215) &&
        put_box(s, "kode:maker", at[0], at[1] + 0.0573, 0.0112, 0.060, 0.058, 0.0121))
      m = mj_compile(s, NULL);
  }
  if (!m) mju_strncpy(err, mjs_getError(s), err_len);
  mj_deleteSpec(s);
  return m;
}

enum { KP_BODY, KP_GEOM, KP_MESH, KP_SITE, KP_ACTUATOR };

int kp_count(const mjModel* m, int what) {
  switch (what) {
    case KP_BODY: return (int)m->nbody;
    case KP_GEOM: return (int)m->ngeom;
    case KP_MESH: return (int)m->nmesh;
    case KP_SITE: return (int)m->nsite;
    case KP_ACTUATOR: return (int)m->nu;
  }
  return 0;
}

const char* kp_name(const mjModel* m, int what, int i) {
  static const int type[] = {mjOBJ_BODY, mjOBJ_GEOM, mjOBJ_MESH, mjOBJ_SITE, mjOBJ_ACTUATOR};
  return mj_id2name(m, type[what], i);
}

double kp_timestep(const mjModel* m) { return m->opt.timestep; }
double kp_time(const mjData* d) { return d->time; }

/* A body: its parent, its mass, and whether nothing holds it (a free joint). */
void kp_body(const mjModel* m, int i, int* parent, double* mass, int* loose) {
  *parent = m->body_parentid[i];
  *mass = m->body_mass[i];
  *loose = m->body_jntnum[i] == 1 && m->jnt_type[m->body_jntadr[i]] == mjJNT_FREE;
}

/* What body @i turns or slides on: mjtJoint of its first joint, or -1; its axis and place on the body, and its range (0 0, no limit). */
int kp_joint(const mjModel* m, int i, double axis[3], double pos[3], double range[2]) {
  if (m->body_jntnum[i] < 1) return -1;
  int j = m->body_jntadr[i];
  mju_copy3(axis, m->jnt_axis + 3 * j);
  mju_copy3(pos, m->jnt_pos + 3 * j);
  range[0] = m->jnt_limited[j] ? m->jnt_range[2 * j] : 0;
  range[1] = m->jnt_limited[j] ? m->jnt_range[2 * j + 1] : 0;
  return m->jnt_type[j];
}

typedef struct {
  int type, body, mesh, group, collides;
  double size[3], pos[3], quat[4];
  float rgba[4];
} kp_geom_t;

void kp_geom(const mjModel* m, int i, kp_geom_t* g) {
  g->type = m->geom_type[i];
  g->body = m->geom_bodyid[i];
  g->mesh = g->type == mjGEOM_MESH ? m->geom_dataid[i] : -1;
  g->group = m->geom_group[i];
  g->collides = m->geom_contype[i] || m->geom_conaffinity[i];
  mju_copy(g->size, m->geom_size + 3 * i, 3);
  mju_copy(g->pos, m->geom_pos + 3 * i, 3);
  mju_copy(g->quat, m->geom_quat + 4 * i, 4);
  int mat = m->geom_matid[i];
  memcpy(g->rgba, mat >= 0 ? m->mat_rgba + 4 * mat : m->geom_rgba + 4 * i, sizeof g->rgba);
}

void kp_site(const mjModel* m, int i, int* body, double pos[3], double quat[4]) {
  mju_copy(quat, m->site_quat + 4 * i, 4);
  *body = m->site_bodyid[i];
  mju_copy(pos, m->site_pos + 3 * i, 3);
}

/*
 * A mesh as MuJoCo keeps it: centred on its mass and turned to its inertia.
 * `pos` and `quat` say what was done to its file's points, scaled by `scale`.
 */
void kp_mesh(const mjModel* m, int i, const float** vert, int* nvert, const int** face, int* nface,
             double scale[3], double pos[3], double quat[4], const char** file) {
  *vert = m->mesh_vert + 3 * m->mesh_vertadr[i];
  *nvert = m->mesh_vertnum[i];
  *face = m->mesh_face + 3 * m->mesh_faceadr[i];
  *nface = m->mesh_facenum[i];
  mju_copy(scale, m->mesh_scale + 3 * i, 3);
  mju_copy(pos, m->mesh_pos + 3 * i, 3);
  mju_copy(quat, m->mesh_quat + 4 * i, 4);
  *file = m->mesh_pathadr[i] >= 0 ? m->paths + m->mesh_pathadr[i] : NULL;
}

/* An actuator that turns a hinge: the hinge's body and its range; 0 if it is another kind. */
int kp_hinge(const mjModel* m, int i, int* body, double range[2]) {
  int j = m->actuator_trnid[2 * i];
  if (m->actuator_trntype[i] != mjTRN_JOINT || j < 0 || m->jnt_type[j] != mjJNT_HINGE) return 0;
  *body = m->jnt_bodyid[j];
  mju_copy(range, m->actuator_ctrlrange + 2 * i, 2);
  return 1;
}

void kp_ctrl(mjData* d, int i, double v) { d->ctrl[i] = v; }

/* The hinge of actuator i put at an angle, at once. */
void kp_place(const mjModel* m, mjData* d, int i, double v) { d->qpos[m->jnt_qposadr[m->actuator_trnid[2 * i]]] = v; }

void kp_servo(const mjModel* m, const mjData* d, int i, double* angle, double* force) {
  *angle = d->qpos[m->jnt_qposadr[m->actuator_trnid[2 * i]]];
  *force = d->actuator_force[i];
}

/* How fast the hinge of actuator i turns. */
double kp_speed(const mjModel* m, const mjData* d, int i) { return d->qvel[m->jnt_dofadr[m->actuator_trnid[2 * i]]]; }

static double linear(double v) { return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4); }

/* How far geom i is along the ray, or -1, and how its surface is turned there. */
static mjtNum ray_to(const mjModel* m, const mjData* d, int i, const mjtNum from[3], const mjtNum dir[3], mjtNum normal[3]) {
  const int type = m->geom_type[i];
  if (type == mjGEOM_MESH) return mj_rayMesh(m, d, i, from, dir, normal);
  if (type == mjGEOM_HFIELD) return mj_rayHfield(m, d, i, from, dir, normal);
  return mju_rayGeom(d->geom_xpos + 3 * i, d->geom_xmat + 9 * i, m->geom_size + 3 * i, from, dir, type, normal);
}

/*
 * What is seen from a site along each of the @n ways (x, y, 1, in the site's
 * own frame): how far it is (-1, nothing), how light its colour is, from 0 to
 * 1, and the cosine it is seen at, three numbers for each way. Neither what
 * carries the site, with all that is fixed to it, nor what only the physics
 * has (groups 3 and up) is seen.
 *
 * mj_ray looks at every shape for every way, and at the faces of what carries
 * the site too. All the ways are in a narrow cone, so what is not in it is left
 * out once for them all.
 */
void kp_look(const mjModel* m, mjData* d, int site, int n, const double* ways, double* seen) {
  const mjtNum *from = d->site_xpos + 3 * site, *turned = d->site_xmat + 9 * site;
  const int own = m->site_bodyid[site], fixed = m->body_weldid[own];
  const mjtNum axis[3] = {turned[2], turned[5], turned[8]};
  /* The cone's half angle, by its tangent and one over its cosine. */
  mjtNum wide = 0;
  for (int k = 0; k < n; k++) wide = mju_max(wide, hypot(ways[3 * k], ways[3 * k + 1]) / ways[3 * k + 2]);
  const mjtNum slant = sqrt(1 + wide * wide);
  mj_markStack(d);
  int *in = mj_stackAllocInt(d, m->ngeom), many = 0;
  for (int i = 0; i < m->ngeom; i++) {
    const int body = m->geom_bodyid[i], mat = m->geom_matid[i];
    if (body == own || (fixed && m->body_weldid[body] == fixed) || m->geom_group[i] > 2) continue;
    if ((mat >= 0 ? m->mat_rgba[4 * mat + 3] : m->geom_rgba[4 * i + 3]) == 0) continue;
    /* A plane has no end. */
    const mjtNum r = m->geom_rbound[i] * (1 + 1e-9);
    if (r > 0) {
      mjtNum to[3], aside[3];
      mju_sub3(to, d->geom_xpos + 3 * i, from);
      const mjtNum ahead = mju_dot3(to, axis);
      mju_addScl3(aside, to, axis, -ahead);
      if (ahead < -r * slant || mju_norm3(aside) > mju_max(ahead, 0) * wide + r * slant + 1e-9) continue;
    }
    in[many++] = i;
  }
  for (int k = 0; k < n; k++) {
    mjtNum dir[3], normal[3] = {0, 0, 0}, far = -1;
    int geom = -1;
    mju_mulMatVec3(dir, turned, ways + 3 * k);
    mju_normalize3(dir);
    for (int j = 0; j < many; j++) {
      const int i = in[j];
      const mjtNum r = m->geom_rbound[i] * (1 + 1e-9);
      if (r > 0) {
        mjtNum to[3], aside[3];
        mju_sub3(to, d->geom_xpos + 3 * i, from);
        const mjtNum ahead = mju_dot3(to, dir);
        mju_addScl3(aside, to, dir, -ahead);
        if (ahead < -r || (geom >= 0 && ahead - r > far) || mju_dot3(aside, aside) > r * r + 1e-12) continue;
      }
      mjtNum turns[3];
      const mjtNum on = ray_to(m, d, i, from, dir, turns);
      if (on < 0 || (geom >= 0 && on >= far)) continue;
      far = on;
      geom = i;
      mju_copy3(normal, turns);
    }
    double* see = seen + 3 * k;
    see[0] = far;
    if (geom < 0) continue;
    const float* c = m->geom_matid[geom] >= 0 ? m->mat_rgba + 4 * m->geom_matid[geom] : m->geom_rgba + 4 * geom;
    see[1] = 0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2]);
    see[2] = mju_abs(mju_dot3(dir, normal));
  }
  mj_freeStack(d);
}

void kp_pose(const mjData* d, int body, double pos[3], double quat[4]) {
  mju_copy(pos, d->xpos + 3 * body, 3);
  mju_copy(quat, d->xquat + 4 * body, 4);
}

/*
 * A hand on a point of a body, pulling it towards `to` as a spring with a
 * damper, both in keeping with what it pulls, so a cube comes along and an arm
 * gives as far as its servos let it. What is loose is held, not hung by that
 * point: it stays as it stood when taken (`as`), and is strong enough a hand
 * for whatever it weighs.
 */
void kp_pull(const mjModel* m, mjData* d, int body, const double at[3], const double to[3], const double as[4], double most) {
  mjtNum p[3], v[6], f[3], none[3] = {0, 0, 0}, arm[3], spin[3];
  mju_mulMatVec3(p, d->xmat + 9 * body, at);
  mju_addTo3(p, d->xpos + 3 * body);
  /* The point's own speed: the body's, and its turning about its middle. */
  mj_objectVelocity(m, d, mjOBJ_BODY, body, v, 0);
  mju_sub3(arm, p, d->xpos + 3 * body);
  mju_cross(spin, v, arm);
  double mass = m->body_subtreemass[body], k = 900 * mass;
  /* What hangs from a joint is held by its servo: enough of a pull to beat it. */
  int loose = m->body_dofnum[body] == 6;
  if (!loose && k < 80) k = 80;
  if (loose) most = mju_max(most, 3 * mass * mju_norm3(m->opt.gravity));
  double c = 2 * mju_sqrt(k * mass);
  for (int a = 0; a < 3; a++) f[a] = k * (to[a] - p[a]) - c * (v[3 + a] + spin[a]);
  mjtNum n = mju_norm3(f);
  if (n > most) mju_scl3(f, f, most / n);
  if (!loose) {
    mj_applyFT(m, d, f, none, p, body, d->qfrc_applied);
    return;
  }
  /* The turn back to how it stood, as fast as the pull: no other turn is asked of its middle. */
  mjtNum back[4], q[4], turn[3], torque[3], inertia = 1 / mju_max(mjMINVAL, m->body_invweight0[2 * body + 1]);
  mju_negQuat(back, d->xquat + 4 * body);
  mju_mulQuat(q, as, back);
  mju_quat2Vel(turn, q, 1);
  for (int a = 0; a < 3; a++) torque[a] = inertia * (900 * turn[a] - 60 * v[a]);
  mj_applyFT(m, d, f, torque, d->subtree_com + 3 * body, body, d->qfrc_applied);
}

void kp_let_go(const mjModel* m, mjData* d) { mju_zero(d->qfrc_applied, (int)m->nv); }

/* The most torque actuator i has; 0, no limit is set. */
double kp_most(const mjModel* m, int i) {
  return m->actuator_forcelimited[i] ? mju_max(mju_abs(m->actuator_forcerange[2 * i]), mju_abs(m->actuator_forcerange[2 * i + 1])) : 0;
}

int kp_touches(const mjData* d) { return d->ncon; }

/* The two geoms, and their bodies, of contact i. */
void kp_touch(const mjModel* m, const mjData* d, int i, int geom[2], int body[2]) {
  for (int k = 0; k < 2; k++) {
    geom[k] = d->contact[i].geom[k];
    body[k] = geom[k] >= 0 ? m->geom_bodyid[geom[k]] : 0;
  }
}

/*
 * How fast the two bodies of contact i went at each other as they touched, in
 * m/s along what they push on, and where. The speeds MuJoCo keeps are those of
 * before the step, so the knock itself has not slowed them down yet.
 */
double kp_knock(const mjModel* m, const mjData* d, int i, double at[3]) {
  const mjContact* c = d->contact + i;
  mjtNum closing = 0;
  mju_copy3(at, c->pos);
  for (int k = 0; k < 2; k++) {
    mjtNum v[6], arm[3], spin[3];
    int body = c->geom[k] >= 0 ? m->geom_bodyid[c->geom[k]] : 0;
    mj_objectVelocity(m, d, mjOBJ_XBODY, body, v, 0);
    mju_sub3(arm, c->pos, d->xpos + 3 * body);
    mju_cross(spin, v, arm);
    mju_addTo3(spin, v + 3);
    /* The contact's normal goes from the first to the second. */
    closing += (k ? -1 : 1) * mju_dot3(spin, c->frame);
  }
  return closing;
}

/* The body fixed to the table, or loose on it, that body i hangs from: itself, if it is one. */
int kp_root(const mjModel* m, int i) { return m->body_rootid[i]; }

/* Does anything of what hangs from body i move? */
int kp_moves(const mjModel* m, int i) {
  for (int b = i; b < m->nbody; b++)
    if (m->body_rootid[b] == i && m->body_dofnum[b]) return 1;
  return 0;
}

/*
 * How far all that hangs from body a is from all that hangs from body b, where
 * they are nearest, of what collides (a mesh by its hull); below 0, one is in
 * the other. `most`: that far, or further.
 */
double kp_apart(const mjModel* m, mjData* d, int a, int b, double most) {
  double least = most;
  mj_markStack(d);
  int *of_a = mj_stackAllocInt(d, m->ngeom), *of_b = mj_stackAllocInt(d, m->ngeom), na = 0, nb = 0;
  for (int i = 0; i < m->ngeom; i++) {
    if (!(m->geom_contype[i] || m->geom_conaffinity[i])) continue;
    const int root = m->body_rootid[m->geom_bodyid[i]];
    if (root == a) of_a[na++] = i;
    if (root == b) of_b[nb++] = i;
  }
  /* The two that may be nearest go first, by the spheres they are in, and then
     most of the others are too far to be worth it. */
  double nearest = most;
  int first[2] = {-1, -1};
  for (int turn = 0; turn < 2; turn++) {
    if (turn && first[0] >= 0) least = mju_min(least, mj_geomDistance(m, d, first[0], first[1], least, NULL));
    for (int k = 0; k < na; k++) {
      for (int l = 0; l < nb; l++) {
        const int i = of_a[k], j = of_b[l];
        if (!((m->geom_contype[i] & m->geom_conaffinity[j]) || (m->geom_contype[j] & m->geom_conaffinity[i]))) continue;
        double far = mju_dist3(d->geom_xpos + 3 * i, d->geom_xpos + 3 * j) - m->geom_rbound[i] - m->geom_rbound[j];
        if (!turn) {
          if (far < nearest) nearest = far, first[0] = i, first[1] = j;
          continue;
        }
        if (far >= least || (i == first[0] && j == first[1])) continue;
        least = mju_min(least, mj_geomDistance(m, d, i, j, least, NULL));
      }
    }
  }
  mj_freeStack(d);
  return least;
}

/* How fast body i goes (m/s) and turns (rad/s). */
void kp_going(const mjModel* m, const mjData* d, int i, double* speed, double* spin) {
  mjtNum v[6];
  mj_objectVelocity(m, d, mjOBJ_BODY, i, v, 0);
  *spin = mju_norm3(v);
  *speed = mju_norm3(v + 3);
}

/* Body i, if it is loose, still and at once there, turned so (w first). 0: it is not loose. */
int kp_put(const mjModel* m, mjData* d, int i, const double pos[3], const double quat[4]) {
  if (m->body_jntnum[i] != 1 || m->jnt_type[m->body_jntadr[i]] != mjJNT_FREE) return 0;
  mjtNum* q = d->qpos + m->jnt_qposadr[m->body_jntadr[i]];
  mju_copy(q, pos, 3);
  mju_copy(q + 3, quat, 4);
  mju_zero(d->qvel + m->body_dofadr[i], 6);
  mj_forward(m, d);
  return 1;
}

/* What body @i's point @at, fixed to it, is thrown by the body's turning alone. */
static void swung(const mjModel* m, mjData* d, int i, const double at[3], mjtNum* jac, double out[3]) {
  mju_zero3(out);
  const mjtNum* turns = d->cvel + 6 * i;
  if (mju_dot3(turns, turns) < 1e-6) return;
  mj_jacDot(m, d, jac, NULL, at, i);
  mju_mulMatVec(out, jac, d->qvel, 3, (int)m->nv);
}

/*
 * mj_step, with a grip that turns with what turns. MuJoCo holds a contact by the
 * speed its two surfaces have now, and leaves out that a surface that goes round
 * is about to go another way: a figure on a turntable crept outwards 7 mm a
 * second. What is left out is put in here, as far as the two turn together: a
 * wheel touches with another point of it each moment, and this is not so for it.
 * It still slides when the friction is not enough, and as soft or firm as the
 * scene says.
 */
void kp_step(const mjModel* m, mjData* d) {
  if (m->opt.cone != mjCONE_ELLIPTIC || m->opt.integrator == mjINT_RK4) {
    mj_step(m, d);
    return;
  }
  mj_step1(m, d);
  mj_markStack(d);
  mjtNum* jac = mj_stackAllocNum(d, 3 * m->nv);
  for (int i = 0; i < d->ncon; i++) {
    const mjContact* c = d->contact + i;
    int a = (int)c->efc_address;
    if (a < 0 || c->dim < 3 || c->geom[0] < 0 || c->geom[1] < 0) continue;
    int i1 = m->geom_bodyid[c->geom[0]], i2 = m->geom_bodyid[c->geom[1]];
    const mjtNum *w1 = d->cvel + 6 * i1, *w2 = d->cvel + 6 * i2;
    double apart[3], one[3], two[3], most = mju_max(mju_dot3(w1, w1), mju_dot3(w2, w2));
    mju_sub3(apart, w2, w1);
    double same = 1 - mju_dot3(apart, apart) / mju_max(most, 1e-6);
    if (same <= 0) continue;
    swung(m, d, i1, c->pos, jac, one);
    swung(m, d, i2, c->pos, jac, two);
    mju_subFrom3(two, one);
    for (int r = 1; r < 3; r++) d->efc_aref[a + r] -= same * mju_dot3(c->frame + 3 * r, two);
  }
  mj_freeStack(d);
  mj_step2(m, d);
}

/*
 * Everything as it starts, but joint j, a hinge or one that slides, at step k
 * of n along where it can go; and what is in what then (kp_touches). `at`: how
 * far it is, rad or m. 0: it is another kind.
 */
int kp_try(const mjModel* m, mjData* d, int j, int k, int n, double* at) {
  mju_copy(d->qpos, m->qpos0, (int)m->nq);
  if (j >= 0) {
    if (m->jnt_type[j] != mjJNT_HINGE && m->jnt_type[j] != mjJNT_SLIDE) return 0;
    if (!m->jnt_limited[j] && m->jnt_type[j] == mjJNT_SLIDE) return 0;
    double from = m->jnt_limited[j] ? m->jnt_range[2 * j] : 0, to = m->jnt_limited[j] ? m->jnt_range[2 * j + 1] : 2 * mjPI;
    *at = d->qpos[m->jnt_qposadr[j]] = from + (to - from) * k / n;
  }
  mj_kinematics(m, d);
  mj_comPos(m, d);
  mj_collision(m, d);
  return 1;
}

int kp_joints(const mjModel* m) { return (int)m->njnt; }
const char* kp_joint_name(const mjModel* m, int j) { return mj_id2name(m, mjOBJ_JOINT, j); }

int kp_slides(const mjModel* m, int j) { return m->jnt_type[j] == mjJNT_SLIDE; }

/* How deep contact i is, the middle of it, and which way it goes in. */
double kp_deep(const mjData* d, int i, double at[3], double along[3]) {
  mju_copy3(at, d->contact[i].pos);
  mju_copy3(along, d->contact[i].frame);
  return -d->contact[i].dist;
}

/* Where geom i is now, and how it is turned (rows). */
void kp_now(const mjData* d, int i, double pos[3], double mat[9]) {
  mju_copy3(pos, d->geom_xpos + 3 * i);
  mju_copy(mat, d->geom_xmat + 9 * i, 9);
}
