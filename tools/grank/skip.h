// NPJB40001 victory countdown. Let the game complete its last tick and
// run the normal reward and save sequence. Never skip the victory scene.
static u32 return_timer(void) {
    u32 mgr=W(0x09fbe874);
    if (!valid(mgr,0x60) || W(QUEST+4)!=0x35303076 ||
        !equal(TASK,"game_task.ovl") || equal(0x0a1bb020,"result.ovl") ||
        W(mgr+16)!=mgr+20 || W(mgr+0x34)!=3 || W(mgr+0x58)!=2 ||
        W(mgr+0x5c)<2 || W(mgr+0x5c)>1800) return 0;
    return mgr+0x5c;
}

static u8 held, consumed;
__attribute__((section(".pad"))) int read_pad(u32 pad, u32 count) {
    int n=((int(*)(u32,u32))0x089659d8)(pad,count);
    if (n>0 && !status.disabled) {
        u32 down=W(pad+4)&1;
        if (!down) consumed=0;
        if (down && !held && status.skip) {
            status.request=1;
            consumed=1;
        }
        if (consumed) W(pad+4)&=~1u;
        held=down;
    }
    return n;
}

// A small RGB565 tab rendered by the PSP GE in the displayed buffer.
static u16 tile[16][128] __attribute__((aligned(64)));
static const u16 corners[] __attribute__((aligned(16)))={
    0,0,176,6,0, 128,16,304,22,0
};
static u32 commands[36] __attribute__((aligned(64)));
static void make_tab(void) {
    // Five columns per glyph, top bit at the bottom.
    static const u8 glyphs[][5]={
        {62,65,65,65,34},{127,73,73,73,65},{0,65,127,65,0},
        {127,8,20,34,65},{127,64,64,64,64},{127,9,9,9,6},
        {62,65,81,33,94},{70,73,73,73,49},{1,1,127,1,1},
        {63,64,64,64,63}
    };
    static const char letters[]="CEIKLPQSTU";
    static const char title[]="SKIP QUEST SELECT";
    for (int y=0;y<16;y++) for (int x=0;x<128;x++) {
        int edge=y==0 || y==15 || x==0 || x==127;
        int key=x>=79 && x<123 && y>=3 && y<13;
        tile[y][x]=edge ? 0x4415 : key ? 0x95ff : 0x2103;
    }
    for (int i=0;title[i];i++) for (int g=0;letters[g];g++) {
        if (title[i]!=letters[g]) continue;
        int left=i<11 ? 7+i*7 : 83+(i-11)*6;
        for (int x=0;x<5;x++) for (int y=0;y<7;y++)
            if (glyphs[g][x]&(1<<y)) tile[4+y][left+x]=i<11 ? 0xffff : 0x2103;
    }
}
static void skip_tab(u32 fb,u32 stride,u32 fmt) {
    u32 timer=return_timer();
    if (timer && status.skip && status.request) {
        W(timer)=1;
        timer=0;
    }
    status.request=0;
    status.skip=timer!=0;
    fb &= 0x1fffffff;
    if (!timer || fb<0x04000000 || fb>=0x04200000 || stride!=512 || fmt>3) return;
    if (!tile[0][0]) make_tab();
    u32 *cmd=commands;
#define GE(op,arg) *cmd++=((u32)(op)<<24)|((arg)&0xffffff)
    GE(0x9c,fb); GE(0x9d,(fb>>8&0xf0000)|stride); GE(0xd2,fmt);
    GE(0xd3,0); GE(0xd4,0); GE(0xd5,479|(271<<10));
    GE(0x17,0); GE(0x1d,0); GE(0x1e,1); GE(0x21,0); GE(0x22,0);
    GE(0x23,0); GE(0xe7,1);
    GE(0xa0,(u32)tile); GE(0xa8,((u32)tile>>8&0xf0000)|128);
    GE(0xb8,0x407); GE(0xc2,0); GE(0xc3,0); GE(0xc6,0);
    GE(0xc7,0x101); GE(0xc9,3); GE(0xcb,0);
    GE(0x13,0); GE(0x10,(u32)corners>>8&0xf0000);
    GE(0x12,0x800102); GE(1,(u32)corners); GE(4,0x60002);
    GE(0xf,0); GE(0xc,0);
#undef GE
    int id=((int(*)(u32,u32,int,u32))0x08965990)((u32)commands,0,-1,0);
    if (id>=0) ((int(*)(int,int))0x08965960)(id,0);
}
