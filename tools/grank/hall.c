// NPJB40001 offline Hall. Compiled for the PSP, without a C runtime.
typedef unsigned char u8;
typedef unsigned short u16;
typedef unsigned int u32;
#define B(p) (*(volatile u8 *)(p))
#define H(p) (*(volatile u16 *)(p))
#define W(p) (*(volatile u32 *)(p))
#define TASK 0x0a05e620
#define NEXT 0x0a25dd2c
#define FILES 0x0a188aaa
#define CURSOR 0x0a2673d8
#define PHASE 0x0a267dd4
#define LAYOUT 0x0a1ad1a8
#define NPCS 0x0a1ad22c
#define QUEST 0x08a3a630
#define ROWS 0x0a0b3fac
#define TEXT 0x096fe9c4
#define MSG(i) W(TEXT + 4*(i))

// First eight bytes are also the launcher's read-only HUD interface, except
// for disabled which the launcher sets before boot for Ad-Hoc and trials.
struct Status { u32 magic; u8 disabled, near, rank, entered, skip, request; };
__attribute__((section(".status"))) volatile struct Status status = {0x31475255,0,0,0,0,0,0};
struct Job { u16 id; u8 species[2]; };
#include "board.h"
static u32 actors[66];
static const struct Job *active;
static u32 applied[2];
static u8 scaled, counter, choosing;
static const char labels[3][16] = {"G1 Single", "G2 Dual", "G3 Special"};

static int valid(u32 p, u32 len) {
    return !(p & 3) && p >= 0x08800000 && p <= 0x0c000000-len;
}
static int equal(u32 p, const char *s) {
    while (*s) if (B(p++) != *s++) return 0;
    return !B(p);
}
static void install(void) {
    if (W(LAYOUT)!=0x01030711 || W(LAYOUT+8)!=NPCS ||
        W(NPCS+28)!=0x88010412 || W(NPCS+52)!=0x0a1ad740) return;
    for (int i=0;i<49;i++) actors[i]=W(NPCS+4*i);
    for (int i=0;i<6;i++) actors[49+i]=actors[7+i];
    actors[55]=(u32)&actors[56];
    for (int i=0;i<10;i++) actors[56+i]=W(0x0a1ad740+4*i);
    actors[56]=0xc44e8000; // -826
    actors[58]=0xc3a40000; // -328
    W(LAYOUT+8)=(u32)actors;
    B(LAYOUT+1)=8;
}

// Change only the low rank draw loop and its LV/star text while choosing.
// Message offsets are relative to the game's English text bank.
static void menu(int on) {
    if (on==choosing) return;
    if (W(ROWS)!=(0x24150007-4*choosing)) return;
    static const u32 original[]={0x5452,0x5456,0x545d};
    if (MSG(0x1bb)!=(choosing ? (u32)labels-TEXT : original[0]) ||
        MSG(0x1c3)!=(choosing ? 0x25d0 : 0x54c6)) return;
    for (int i=0;i<3;i++) MSG(0x1bb+i)=on ? (u32)labels[i]-TEXT : original[i];
    MSG(0x1c3)=on ? 0x25d0 : 0x54c6;
    W(ROWS)=on ? 0x24150003 : 0x24150007;
    ((void (*)(void))0x08965918)();
    choosing=on;
}

static void preview(void) {
    u32 bank=W(PHASE+8);
    if (!valid(bank,0x6000) || H(PHASE+20)!=4066 || W(bank+84)!=0x2e50 ||
        W(bank+88)!=0x3068 || H(bank+0x2e50+28)!=10822) return;
    static const u32 header[]={4,1000,12000,4000,90000,0,0x304c,7<<16|10722,
        0x311,2<<24,1,1<<16|5,1,1<<16|54,0,54<<16|5,0,0};
    for (int i=0;i<18;i++) W(bank+0x2e50+4*i)=header[i];
    static const char *const card[]={"Icebound Rivals","Hunt Barioth and\nJade Barroth",
        "Reward Zero\nTime Over","Two hunters of the ice\nblock the mountain pass.\nHunt both so our couriers\ncan cross safely.",
        "Baggi\nBullfango","Guild Couriers"};
    u32 off=0x2e98;
    for (int i=0;i<6;i++) {
        W(bank+0x3034+4*i)=off;
        const char *s=card[i];
        do { B(bank+off++)=*s; } while (*s++);
        off=(off+3)&~3u;
    }
}

static int hunter(void) {
    u32 table=W(0x09fbe794), local=0;
    if (!valid(table,32)) return 0;
    for (int i=0;i<6;i++) {
        u32 p=W(table+8+4*i);
        if (!valid(p,0x153e) || H(p+0x60) || !valid(W(p),0xac) ||
            W(W(p)+0xa8)!=0x088a58dc) continue;
        if (local && local!=p) return 0;
        local=p;
    }
    return local!=0;
}
// The freestanding ABI passes float bits in integer registers. Use the
// PSP FPU for the actual single-precision multiply by 1.2.
extern u32 attack_boost(u32 rate);
__asm__(".text\n.set push\n.set hardfloat\n.set noreorder\n"
        "attack_boost:\n"
        "lui $v0, 0x3f99\nori $v0, $v0, 0x999a\n"
        "mtc1 $a0, $f0\nmtc1 $v0, $f2\nnop\n"
        "mul.s $f0, $f0, $f2\nmfc1 $v0, $f0\njr $ra\nnop\n.set pop");
static void hunt(void) {
    status.entered=1;
    u32 off=W(QUEST);
    if (off<64 || off>=4096 || (off&1) || W(QUEST+4)!=0x35303076 ||
        H(QUEST+off+28)!=active->id || equal(0x0a1bb020,"result.ovl") || !hunter()) return;
    for (int i=0;i<20;i++) {
        u32 p=W(0x0a1b0ae0+4*i);
        if (!valid(p,0x28a)) continue;
        u8 kind=B(p+0x62);
        for (int j=0;j<2;j++) {
            if (!kind || kind!=active->species[j]) continue;
            if (!(scaled & (1<<j))) {
                u32 hp=H(p+0x288);
                if (!hp || hp>32767 || hp!=H(p+0x246)) continue;
                hp+=hp/2;
                H(p+0x246)=H(p+0x288)=hp>32767 ? 32767 : hp;
                scaled|=1<<j;
            }
            // Refresh when the game recalculates attack, never stack.
            u32 rate=W(p+0x1e0);
            if (rate && rate<0x7f800000 && rate!=applied[j]) {
                applied[j]=attack_boost(rate);
                W(p+0x1e0)=applied[j];
            }
        }
    }
}
#include "skip.h"
static void frame(void) {
    status.near=0;
    if (!equal(TASK,"lobby_task.ovl")) {
        counter=choosing=0;
        if (equal(TASK,"game_task.ovl")) {
            if (active) hunt();
        }
        return;
    }
    if (status.entered) { active=0; status.entered=0; }
    u32 player=W(0x08ab3640);
    if (!valid(player,0x60476)) return;
    int hr6=B(player+0x5148)>=5;
    if (hr6) install();
    if (W(0x0a055ea0)!=0x30765f50 || W(0x0a055ea4)!=0x31306130 || W(NEXT-4)!=NEXT) return;
    u32 npc=W(0x0a26a680), state=W(NEXT);
    int selected=hr6 && valid(npc,0x414) && W(npc)==0x0a1ca828 &&
        W(npc+0x410)==(u32)&actors[56] &&
        (W(NEXT+12)==npc || (state==2 && W(NEXT+8)==npc));
    status.near=selected && !state;
    u16 booked=B(0x0a25de79)==1 ? H(player+0x60472) : 0;
    if (!state && active && active->id!=booked) active=0;
    if (state!=2) {
        if (counter) {
            menu(0);
            for (int i=0;i<3;i++) if (H(FILES+2*i)==4066) H(FILES+2*i)=4059+i;
            counter=0;
        }
        return;
    }
    if (!counter && selected && B(PHASE)==3 && !booked && W(0x0a267d70)==1 &&
        H(FILES)==4059 && H(FILES+2)==4060 && H(FILES+4)==4061) {
        counter=1;
        for (int i=0;i<3;i++) {
            H(FILES+2*i)=4066;
            B(0x0a268848+i)=counts[i];
            for (int j=0;j<counts[i];j++) H(0x0a267dec+202*i+2*j)=board[i][j].id;
        }
        W(CURSOR)=0;
    }
    if (!counter) return;
    menu(B(PHASE)==3);
    if (B(PHASE)==3) {
        u32 r=W(CURSOR);
        if (r>2) W(CURSOR)=r==3 ? 0 : 2;
        status.rank=W(CURSOR);
    }
    int r=status.rank;
    if (r==1 && B(PHASE)==5) preview();
    if (!active && booked && booked==H(0x0a267dc8)) {
        for (int i=0;i<counts[r];i++) if (board[r][i].id==booked) {
            active=&board[r][i];
            scaled=0;
            applied[0]=applied[1]=0;
        }
    }
}
__attribute__((section(".display"))) int display(u32 p,u32 w,u32 fmt,u32 sync) {
    if (!status.disabled) { frame(); skip_tab(p,w,fmt); }
    return ((int (*)(u32,u32,u32,u32))0x089659c8)(p,w,fmt,sync);
}
