/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file app_ao.c
 * @brief The app's Active Object: the errand as states, and a worker for the laser and the screen, which wait.
 *
 * The top button sets the robot going, and stops it. A stop is two marks
 * across the line: the first says that the second is near. At a stop it lifts
 * the pot, if there is one; at the next it leaves it there, backs away and
 * waits for the button. Anything in its way makes it stand still until it is
 * gone.
 *
 * The laser only says how far the nearest thing is, so the place tells the pot
 * from an obstacle: from the first mark on, the pot can only be where the
 * second one puts it. Whatever is nearer than that is in the way, and so is
 * anything at all where there is no stop.
 *
 *     waiting    no module on J3
 *     setup      the module is there; its laser is started
 *     fitted     all works; it looks at the laser and tells the watchdog so
 *       ready      still, until the button
 *       errand     the button again stops it
 *         following   along the line until a stop, with the pot up or without it
 *         pushing     a little farther, until the pot is right in the fork
 *         lifting     still, while the fork goes up
 *         lowering    still, while it goes down
 *         leaving     backwards, out of the pot
 *
 * Wires, on the Robotics module: the left motor on MOTOR A and the right one
 * on MOTOR B, so that a positive power goes forward; the lift's servo on J402;
 * the line sensor's OUT1 (left), OUT2 and OUT3 on GPIO16, 17 and 18; the
 * VL53L1X on SDA and SCL.
 *
 * The 5 V are the battery's, 1 A at most for all: the motors never change
 * speed at once (RAMP_MS), and they stand still while the servo moves.
 */
#include "app_ao.h"

#include <math.h>
#include <stdbool.h>

#include "kode_worker.h"
#include "robotics_sys.h"

#include "distance.h"
#include "line.h"
#include "screen.h"

#define TAG "app.ao"   /**< This file's log tag. */

#define APP_WORKER_NAME         "app_worker"   /**< The worker's task name. */
#define APP_WORKER_STACK_BYTES  8192U          /**< The worker's stack, in PSRAM: the least the SDK's own workers get. */
#define APP_WORKER_DEPTH        4U             /**< Jobs that may wait besides the one running: a look of the laser and some texts. */

#define TICK_MS        10U      /**< It looks at the line and steers a hundred times a second. */
#define MS_PER_S       1000.0f  /**< Milliseconds in a second.                                 */
#define WATCHDOG_MS    1000U    /**< Nothing asked for this long: the module stops all.        */
#define FEED_MS        100U     /**< How often the watchdog is told that the app is alive.     */
#define MISSING_MS     5000U    /**< How often it asks for the module while there is none.     */

/* ---- Driving, in % of the motors ---- */
#define FULL           100.0f   /**< The most.                                                 */
#define CRUISE         55.0f    /**< Along the line.                                           */
#define SLOW           30.0f    /**< Near the pot.                                             */
#define RAMP_MS        60U      /**< From still to full: with more, it steers too late.        */
#define STEER          6.0f     /**< For each mm that the line is off to a side.               */
#define STEER_RATE     0.30f    /**< For each mm a second that it goes off.                    */
#define LOST_MS        600U     /**< Without the line for this long, it gives up.              */

/* ---- The pot ---- */
#define FORK_DOWN      45U      /**< The servo's angle with the fork down.                     */
#define FORK_UP        80U      /**< And up.                                                   */
#define FORK_SPEED     40U      /**< Degrees a second.                                         */
#define FORK_LOOK_MS   50U      /**< How often it looks whether the servo is there.            */
#define FORK_REST_MS   250U     /**< The servo itself gets there a moment later.               */
#define PUSH_MS        100U     /**< From the mark until the pot is right in the fork.         */
#define UP_PAUSE_MS    300U     /**< Still, before the fork goes up.                           */
#define DOWN_PAUSE_MS  400U     /**< Still, before the fork goes down.                         */
#define AWAY_MS        900U     /**< Backwards, out of the pot it left.                        */
#define AWAY_MM        40.0f    /**< Where that leaves it, before the second mark: measured in Kode Emu. */

/* ---- The stops, and what is in the way ---- */
#define STOP_MM        110.0f   /**< From a stop's first mark to the second.                   */
#define PASSED_MM      440.0f   /**< Farther than this from a first mark, its second never came: the next stop is farther. */
#define SLOW_MM_S      100.0f   /**< What SLOW is on the floor, from one mark to the other.    */
#define POT_MM         43.0f    /**< How far the laser sees the pot from the second mark.      */
#define ABOUT_MM       35.0f    /**< The pot may be this much nearer or farther.               */
#define BLOCKED_MM     120U     /**< Nearer than this, it stops. The fork reaches 65.          */
#define CLEAR_MM       140U     /**< Farther than this for CLEAR_MS, it goes on.               */
#define CLEAR_MS       500U     /**< See CLEAR_MM.                                             */
#define BLIND_MS       400U     /**< After a mark, no other is looked for in this long.        */

/** @brief The app's own signals: they start at MAX_SIG and are posted, never published. */
enum AppAoSignals
{
    APP_TICK_SIG = MAX_SIG,   /**< TICK_MS went by, with the module fitted.  */
    APP_PAUSE_SIG,            /**< What a state waits for is over.           */
    APP_LASER_UP_SIG,         /**< The worker started the laser, or did not. */
    APP_LASER_MM_SIG,         /**< The worker read the laser.                */
    APP_SAID_SIG              /**< The worker showed a text.                 */
};

/** @brief How far a move of the fork is. */
typedef enum {
    FORK_STILL = 0,   /**< The motors have just stopped. */
    FORK_MOVING,      /**< The servo is on its way.      */
    FORK_THERE        /**< Its pulse is there.           */
} fork_t;

/** @brief What one look at the line and the laser says to do. */
typedef enum {
    GO_ON = 0,   /**< Nothing new.        */
    AT_STOP,     /**< A stop's second mark. */
    NO_LINE      /**< The line is lost.   */
} found_t;

/** @brief The Active Object's own state, private to this file. */
typedef struct {
    QActive       super;       /**< The QP/C base; must stay first.                           */
    QTimeEvt      tick;        /**< APP_TICK_SIG.                                             */
    QTimeEvt      pause;       /**< APP_PAUSE_SIG.                                            */
    kode_worker_t worker;      /**< Runs what waits, off the Active Object's step.            */
    uint16_t      laser_seq;   /**< The job that starts the laser, the last one asked.        */
    bool          laser_asked; /**< A look of the laser is with the worker.                   */
    uint16_t      mm;          /**< What the laser saw last.                                  */
    uint32_t      fed_ms;      /**< Since the watchdog was told.                              */
    line_t        line;        /**< What the eyes saw last.                                   */
    float         off_before;  /**< Where the line was a tick ago, mm.                        */
    uint32_t      lost_ms;     /**< Without the line.                                         */
    uint32_t      blind_ms;    /**< Left until it looks for marks again.                      */
    uint32_t      clear_ms;    /**< With nothing in the way.                                  */
    bool          blocked;     /**< It stands still for something in the way.                 */
    bool          near;        /**< Between a stop's two marks...                             */
    float         gone_mm;     /**< ...and how far from the first.                            */
    bool          carrying;    /**< The pot is up.                                            */
    fork_t        fork;        /**< How far the fork's move is.                               */
    bool          stop_asked;  /**< The button was pressed while the fork moved.              */
} AppAo;

static QEvtPtr     s_queue[KQP_AO_QUEUE_LEN];                            /**< Its event queue. */
static StackType_t s_stack[KQP_AO_STACK_BYTES / sizeof(StackType_t)];    /**< Its stack, in words. */
static AppAo       s_ao;                                                 /**< The one instance. */

QActive * const AO_App = &s_ao.super;

static QState AppAo_initial(AppAo * const me, void const * const par);
static QState AppAo_waiting(AppAo * const me, QEvt const * const e);
static QState AppAo_setup(AppAo * const me, QEvt const * const e);
static QState AppAo_fitted(AppAo * const me, QEvt const * const e);
static QState AppAo_ready(AppAo * const me, QEvt const * const e);
static QState AppAo_errand(AppAo * const me, QEvt const * const e);
static QState AppAo_following(AppAo * const me, QEvt const * const e);
static QState AppAo_pushing(AppAo * const me, QEvt const * const e);
static QState AppAo_lifting(AppAo * const me, QEvt const * const e);
static QState AppAo_lowering(AppAo * const me, QEvt const * const e);
static QState AppAo_leaving(AppAo * const me, QEvt const * const e);

void AppAo_ctor(void)
{
    QActive_ctor(&s_ao.super, Q_STATE_CAST(&AppAo_initial));
    QTimeEvt_ctorX(&s_ao.tick, &s_ao.super, (enum_t)APP_TICK_SIG, 0U);
    QTimeEvt_ctorX(&s_ao.pause, &s_ao.super, (enum_t)APP_PAUSE_SIG, 0U);
    s_ao.mm = DISTANCE_NONE;
}

void AppAo_start(void)
{
    /* A named task: an assert then names it instead of "AO". */
    QActive_setAttr(AO_App, TASK_NAME_ATTR, "app_ao");
    /* The lowest user priority, where it can only ever delay itself. */
    QACTIVE_START(AO_App, KODE_PRIO_USER_LOW, s_queue, Q_DIM(s_queue),
                  s_stack, sizeof(s_stack), (void *)0);
}

/* ---- What waits, on the worker ---- */

/**
 * @brief The job that starts the laser.
 * @param arg   Unused.
 * @param value Unused.
 * @return KODE_OK; KODE_ERROR when it does not answer.
 */
static kode_status_t laser_start(void *arg, uint32_t *value)
{
    kode_status_t rc = KODE_ERROR;

    (void)arg;
    *value = 0U;
    if ( distance_begin() )
    {
        rc = KODE_OK;
    }
    return rc;
}

/**
 * @brief The job that reads it.
 * @param arg   Unused.
 * @param value Receives the distance, mm.
 * @return KODE_OK.
 */
static kode_status_t laser_read(void *arg, uint32_t *value)
{
    (void)arg;
    *value = distance_mm();
    return KODE_OK;
}

/**
 * @brief Have a text shown.
 * @param me   The Active Object.
 * @param text The text, a constant.
 */
static void say(AppAo * const me, char const *text)
{
    if ( KODE_OK != kode_worker_submit(&me->worker, &screen_say, (void *)text, (enum_t)APP_SAID_SIG, NULL) )
    {
        KLOG_W(TAG, "not shown: %s", text);
    }
}

/* ---- What moves ---- */

/**
 * @brief Drive both motors, in %; what is over 100 is 100.
 * @param left  The left one.
 * @param right The right one.
 */
static void drive(float left, float right)
{
    (void)robotics_sys_motor_drive(ROBOTICS_MOTOR_A, (int8_t)lroundf(fmaxf(-FULL, fminf(FULL, left))));
    (void)robotics_sys_motor_drive(ROBOTICS_MOTOR_B, (int8_t)lroundf(fmaxf(-FULL, fminf(FULL, right))));
}

/** @brief Stop both motors, braked. */
static void stand(void)
{
    (void)robotics_sys_motor_brake(ROBOTICS_MOTOR_A);
    (void)robotics_sys_motor_brake(ROBOTICS_MOTOR_B);
}

/**
 * @brief The next step of a move of the fork, at each APP_PAUSE_SIG.
 * @param me   The Active Object.
 * @param deg  Where the servo goes.
 * @param text What is said as it starts.
 * @return true once it is there.
 */
static bool fork_step(AppAo * const me, uint8_t deg, char const *text)
{
    robotics_status_t st;
    uint32_t          next_ms = FORK_LOOK_MS;
    bool              there   = false;

    if ( FORK_STILL == me->fork )
    {
        say(me, text);
        (void)robotics_sys_servo_angle(ROBOTICS_SERVO_1, deg);
        me->fork = FORK_MOVING;
    }
    else if ( FORK_MOVING == me->fork )
    {
        if ( (KODE_OK != robotics_sys_status_read(&st)) || !st.servo_moving )
        {
            me->fork = FORK_THERE;
            next_ms = FORK_REST_MS;
        }
    }
    else
    {
        there = true;
    }
    if ( !there )
    {
        QTimeEvt_armX(&me->pause, KQP_TICKS_PER_MS(next_ms), 0U);
    }
    return there;
}

/**
 * @brief Stand still, and start a move of the fork a moment later.
 * @param me       The Active Object.
 * @param pause_ms How much later.
 */
static void fork_begin(AppAo * const me, uint32_t pause_ms)
{
    stand();
    me->fork = FORK_STILL;
    me->stop_asked = false;
    QTimeEvt_armX(&me->pause, KQP_TICKS_PER_MS(pause_ms), 0U);
}

/* ---- What it sees ---- */

/**
 * @brief Every tick with the module fitted: ask for the laser's next look, and tell the watchdog.
 * @param me The Active Object.
 */
static void keep_up(AppAo * const me)
{
    (void)QTimeEvt_rearm(&me->tick, KQP_TICKS_PER_MS(TICK_MS));
    if ( !me->laser_asked )
    {
        me->laser_asked = (KODE_OK == kode_worker_submit(&me->worker, &laser_read, NULL, (enum_t)APP_LASER_MM_SIG, NULL));
    }
    me->fed_ms += TICK_MS;
    if ( FEED_MS <= me->fed_ms )
    {
        me->fed_ms = 0U;
        (void)robotics_sys_watchdog_set(WATCHDOG_MS);
    }
}

/**
 * @brief Note a mark across the line.
 * @param me The Active Object.
 * @return true when it is a stop's second one.
 */
static bool at_mark(AppAo * const me)
{
    bool const second = me->near;

    me->near = !second;
    if ( !second )
    {
        me->gone_mm = 0.0f;
        me->blind_ms = BLIND_MS;
    }
    return second;
}

/**
 * @brief Is something in the way? It says so when that changes.
 * @param me The Active Object.
 * @return true to stand still.
 */
static bool is_blocked(AppAo * const me)
{
    /* The pot it looks for can only be where the second mark puts it. */
    bool const pot = !me->carrying && me->near && ((POT_MM + STOP_MM - me->gone_mm - ABOUT_MM) < (float)me->mm);
    bool       now = false;

    if ( (CLEAR_MM > me->mm) && !pot )
    {
        me->clear_ms = 0U;
    }
    else
    {
        me->clear_ms += TICK_MS;
    }
    if ( me->blocked )
    {
        now = (CLEAR_MS > me->clear_ms);
    }
    else
    {
        now = (BLOCKED_MM > me->mm) && !pot;
    }
    if ( now && !me->blocked )
    {
        say(me, "Something is in the way");
    }
    else if ( !now && me->blocked )
    {
        say(me, "On my way");
    }
    else
    {
        /* As it was. */
    }
    me->blocked = now;
    return now;
}

/**
 * @brief Steer by where the line is, and count the way.
 * @param me The Active Object.
 */
static void steer(AppAo * const me)
{
    float off   = me->line.off_mm;
    float speed = CRUISE;
    float turn  = 0.0f;

    if ( me->line.mark )
    {
        /* Over a mark the line is on both sides: straight on. */
        off = 0.0f;
    }
    if ( me->near && !me->carrying )
    {
        /* Only without the pot: with it up, SLOW hardly gets out of a bend. */
        speed = SLOW;
    }
    turn = ((STEER * off) + (STEER_RATE * (off - me->off_before) * MS_PER_S / (float)TICK_MS)) * speed / CRUISE;
    me->off_before = off;
    /* The inner wheel stands still at most: the other way, the SDK would brake it first. */
    drive(fmaxf(0.0f, speed - turn), fmaxf(0.0f, speed + turn));
    if ( TICK_MS < me->blind_ms )
    {
        me->blind_ms -= TICK_MS;
    }
    else
    {
        me->blind_ms = 0U;
    }
    me->gone_mm += SLOW_MM_S * (float)TICK_MS / MS_PER_S;
}

/**
 * @brief One tick along the line.
 * @param me The Active Object.
 * @return What was found.
 */
static found_t follow(AppAo * const me)
{
    found_t found = GO_ON;

    line_look(&me->line);
    if ( me->line.seen )
    {
        me->lost_ms = 0U;
    }
    else
    {
        me->lost_ms += TICK_MS;
    }
    if ( LOST_MS < me->lost_ms )
    {
        me->near = false;
        found = NO_LINE;
    }
    else if ( me->line.mark && (0U == me->blind_ms) && at_mark(me) )
    {
        found = AT_STOP;
    }
    else
    {
        /* The second mark never came: somebody moved the robot. */
        me->near = me->near && (PASSED_MM > me->gone_mm);
        if ( is_blocked(me) )
        {
            stand();
        }
        else
        {
            steer(me);
        }
    }
    return found;
}

/**
 * @brief Is this event a press of the top button?
 * @param e The event, a BUTTON_EVT_SIG.
 * @return true when it is.
 */
static bool is_top_press(QEvt const * const e)
{
    ButtonEvt const * const button = Q_EVT_CAST(ButtonEvt);

    return button->pressed && (KODE_SYS_BUTTON_TOP == (uint32_t)button->id);
}

/* ---- The states ---- */

/**
 * @brief The initial transition: subscribe, start the worker and the module's owner, then wait for the module.
 * @param me  The Active Object.
 * @param par Unused.
 * @return The transition to AppAo_waiting.
 */
static QState AppAo_initial(AppAo * const me, void const * const par)
{
    kode_status_t rc;

    (void)par;
    QActive_subscribe(&me->super, BUTTON_EVT_SIG);

    /* Here and not in a state: the initial transition runs once, and a worker starts once. */
    rc = kode_worker_start(&me->worker, &me->super, APP_WORKER_NAME, APP_WORKER_STACK_BYTES,
                           (uint8_t)KODE_PRIO_USER_LOW, (uint8_t)APP_WORKER_DEPTH);
    if ( KODE_OK != rc )
    {
        KLOG_E(TAG, "the worker did not start (status %d)", (int)rc);
    }
    rc = robotics_sys_begin();
    if ( KODE_OK == rc )
    {
        rc = robotics_sys_subscribe(&me->super);
    }
    if ( KODE_OK != rc )
    {
        KLOG_E(TAG, "the Robotics' owner did not start (status %d)", (int)rc);
    }
    KLOG_I(TAG, "up");
    return Q_TRAN(&AppAo_waiting);
}

/**
 * @brief There is no module on J3.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() once it is there, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_waiting(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            QTimeEvt_armX(&me->pause, KQP_TICKS_PER_MS(MISSING_MS), 0U);
            status = Q_HANDLED();
            break;
        }
        case Q_EXIT_SIG:
        {
            (void)QTimeEvt_disarm(&me->pause);
            status = Q_HANDLED();
            break;
        }
        case ROBOTICS_MODULE_FOUND_SIG:
        {
            status = Q_TRAN(&AppAo_setup);
            break;
        }
        case APP_PAUSE_SIG:
        {
            /* News that finds the queue full is lost, so it looks too. */
            if ( robotics_sys_is_present() )
            {
                status = Q_TRAN(&AppAo_setup);
            }
            else
            {
                say(me, "Plug the Robotics module in");
                QTimeEvt_armX(&me->pause, KQP_TICKS_PER_MS(MISSING_MS), 0U);
                status = Q_HANDLED();
            }
            break;
        }
        default:
        {
            status = Q_SUPER(&QHsm_top);
            break;
        }
    }
    return status;
}

/**
 * @brief The module is there: its settings, the eyes' pins and the laser, each time it comes.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() when the laser has answered or not, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_setup(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            (void)robotics_sys_motor_set_ramp(RAMP_MS);
            (void)robotics_sys_servo_set_speed(ROBOTICS_SERVO_1, FORK_SPEED);
            line_begin();
            me->near = false;
            me->carrying = false;
            if ( KODE_OK != kode_worker_submit(&me->worker, &laser_start, NULL, (enum_t)APP_LASER_UP_SIG, &me->laser_seq) )
            {
                KLOG_E(TAG, "the worker took no job");
            }
            status = Q_HANDLED();
            break;
        }
        case APP_LASER_UP_SIG:
        {
            kode_worker_done_t const * const done = Q_EVT_CAST(kode_worker_done_t);

            status = Q_HANDLED();
            /* An answer to an older job is of a module that left. */
            if ( me->laser_seq == done->seq )
            {
                (void)robotics_sys_servo_angle(ROBOTICS_SERVO_1, FORK_DOWN);
                if ( KODE_OK == done->status )
                {
                    say(me, "Press the top button");
                }
                else
                {
                    say(me, "The laser does not answer");
                }
                status = Q_TRAN(&AppAo_ready);
            }
            break;
        }
        case ROBOTICS_MODULE_LOST_SIG:
        {
            status = Q_TRAN(&AppAo_waiting);
            break;
        }
        default:
        {
            status = Q_SUPER(&QHsm_top);
            break;
        }
    }
    return status;
}

/**
 * @brief All works: the laser is read and the watchdog told, whatever it does.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() when the module leaves, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_fitted(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            me->laser_asked = false;
            me->mm = DISTANCE_NONE;
            me->fed_ms = 0U;
            (void)robotics_sys_watchdog_set(WATCHDOG_MS);
            QTimeEvt_armX(&me->tick, KQP_TICKS_PER_MS(TICK_MS), 0U);
            status = Q_HANDLED();
            break;
        }
        case Q_EXIT_SIG:
        {
            (void)QTimeEvt_disarm(&me->tick);
            status = Q_HANDLED();
            break;
        }
        case APP_TICK_SIG:
        {
            keep_up(me);
            status = Q_HANDLED();
            break;
        }
        case APP_LASER_MM_SIG:
        {
            me->mm = (uint16_t)Q_EVT_CAST(kode_worker_done_t)->value;
            me->laser_asked = false;
            status = Q_HANDLED();
            break;
        }
        case ROBOTICS_MODULE_LOST_SIG:
        {
            say(me, "The Robotics module is gone");
            status = Q_TRAN(&AppAo_waiting);
            break;
        }
        default:
        {
            status = Q_SUPER(&QHsm_top);
            break;
        }
    }
    return status;
}

/**
 * @brief Still, until the top button.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() at the button, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_ready(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case BUTTON_EVT_SIG:
        {
            status = Q_HANDLED();
            if ( is_top_press(e) )
            {
                if ( me->carrying )
                {
                    say(me, "Carrying it");
                }
                else
                {
                    say(me, "Looking for the pot");
                }
                status = Q_TRAN(&AppAo_following);
            }
            break;
        }
        default:
        {
            status = Q_SUPER(&AppAo_fitted);
            break;
        }
    }
    return status;
}

/**
 * @brief On its way: the top button stops it.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() at the button, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_errand(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_EXIT_SIG:
        {
            (void)QTimeEvt_disarm(&me->pause);
            stand();
            status = Q_HANDLED();
            break;
        }
        case BUTTON_EVT_SIG:
        {
            status = Q_HANDLED();
            if ( is_top_press(e) )
            {
                say(me, "Stopped. Top button: go on");
                status = Q_TRAN(&AppAo_ready);
            }
            break;
        }
        default:
        {
            status = Q_SUPER(&AppAo_fitted);
            break;
        }
    }
    return status;
}

/**
 * @brief Along the line until a stop, standing still while something is in the way.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() at a stop or with no line, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_following(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            me->off_before = 0.0f;
            me->lost_ms = 0U;
            me->blind_ms = BLIND_MS;
            me->clear_ms = 0U;
            me->blocked = false;
            status = Q_HANDLED();
            break;
        }
        case APP_TICK_SIG:
        {
            found_t const found = follow(me);

            keep_up(me);
            status = Q_HANDLED();
            if ( NO_LINE == found )
            {
                say(me, "Where is the line?");
                status = Q_TRAN(&AppAo_ready);
            }
            else if ( AT_STOP == found )
            {
                if ( me->carrying )
                {
                    status = Q_TRAN(&AppAo_lowering);
                }
                else if ( (POT_MM + ABOUT_MM) > (float)me->mm )
                {
                    status = Q_TRAN(&AppAo_pushing);
                }
                else
                {
                    /* An empty stop: on to the next. */
                    status = Q_TRAN(&AppAo_following);
                }
            }
            else
            {
                /* Still on its way. */
            }
            break;
        }
        default:
        {
            status = Q_SUPER(&AppAo_errand);
            break;
        }
    }
    return status;
}

/**
 * @brief A little farther, until the pot is right in the fork.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() when it is, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_pushing(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            drive(SLOW, SLOW);
            QTimeEvt_armX(&me->pause, KQP_TICKS_PER_MS(PUSH_MS), 0U);
            status = Q_HANDLED();
            break;
        }
        case APP_PAUSE_SIG:
        {
            status = Q_TRAN(&AppAo_lifting);
            break;
        }
        default:
        {
            status = Q_SUPER(&AppAo_errand);
            break;
        }
    }
    return status;
}

/**
 * @brief The fork goes up. The button waits until it is there: the motors are still.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() once it is up, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_lifting(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            fork_begin(me, UP_PAUSE_MS);
            status = Q_HANDLED();
            break;
        }
        case BUTTON_EVT_SIG:
        {
            me->stop_asked = me->stop_asked || is_top_press(e);
            status = Q_HANDLED();
            break;
        }
        case APP_PAUSE_SIG:
        {
            status = Q_HANDLED();
            if ( fork_step(me, FORK_UP, "Up it goes") )
            {
                me->carrying = true;
                if ( me->stop_asked )
                {
                    say(me, "Stopped. Top button: go on");
                    status = Q_TRAN(&AppAo_ready);
                }
                else
                {
                    say(me, "Carrying it");
                    status = Q_TRAN(&AppAo_following);
                }
            }
            break;
        }
        default:
        {
            status = Q_SUPER(&AppAo_errand);
            break;
        }
    }
    return status;
}

/**
 * @brief The fork goes down. The button waits until it is there, as in AppAo_lifting().
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() once it is down, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_lowering(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            fork_begin(me, DOWN_PAUSE_MS);
            status = Q_HANDLED();
            break;
        }
        case BUTTON_EVT_SIG:
        {
            me->stop_asked = me->stop_asked || is_top_press(e);
            status = Q_HANDLED();
            break;
        }
        case APP_PAUSE_SIG:
        {
            status = Q_HANDLED();
            if ( fork_step(me, FORK_DOWN, "Here it stays") )
            {
                me->carrying = false;
                if ( me->stop_asked )
                {
                    say(me, "Stopped. Top button: go on");
                    status = Q_TRAN(&AppAo_ready);
                }
                else
                {
                    status = Q_TRAN(&AppAo_leaving);
                }
            }
            break;
        }
        default:
        {
            status = Q_SUPER(&AppAo_errand);
            break;
        }
    }
    return status;
}

/**
 * @brief Backwards, out of the pot it left.
 * @param me The Active Object.
 * @param e  The event.
 * @return Q_TRAN() when it is out, Q_HANDLED() for what it handles, Q_SUPER() otherwise.
 */
static QState AppAo_leaving(AppAo * const me, QEvt const * const e)
{
    QState status;

    switch ( e->sig )
    {
        case Q_ENTRY_SIG:
        {
            drive(-SLOW, -SLOW);
            QTimeEvt_armX(&me->pause, KQP_TICKS_PER_MS(AWAY_MS), 0U);
            status = Q_HANDLED();
            break;
        }
        case APP_PAUSE_SIG:
        {
            /* It is between the two marks again, the pot in front of it. */
            me->near = true;
            me->gone_mm = STOP_MM - AWAY_MM;
            say(me, "Done. Top button: again");
            status = Q_TRAN(&AppAo_ready);
            break;
        }
        default:
        {
            status = Q_SUPER(&AppAo_errand);
            break;
        }
    }
    return status;
}
