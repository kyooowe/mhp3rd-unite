//! Runtime improvements for MHP3rd HD (NPJB40001) Armor and Felyne skill descriptions.
//!
//! When the English-patched NPJB40001 UI text container loads into guest RAM at
//! `0x096fe9a0`, this module repacks the isolated string ranges for Armor Skill
//! Trees (`[3:1..=101]`), Active Armor Skills (`[3:102..=311]`), Felyne Comrade
//! Skills (`[0:2164..=2215]`), and Felyne Kitchen Skills (`[0:2335..=2404]`)
//! strictly within their original byte capacities without shifting neighboring
//! sections or guest allocations.

use crate::cpu::CpuState;
use crate::memory::PspMemory;

const CONTAINER_ADDR: u32 = 0x096f_e9a0;
const EXPECTED_HEADER: [u32; 9] = [
    7, 8, 0x24, 0x1309f, 0x1332e, 0x13b1f, 0x17d18, 0x17f52, 0x18190,
];
const SEC0_ADDR: u32 = CONTAINER_ADDR + EXPECTED_HEADER[2];
const SEC3_ADDR: u32 = CONTAINER_ADDR + EXPECTED_HEADER[5];
const QUICK_SHEATHE_INDEX: u32 = 309;
const QUICK_SHEATHE_ORIGINAL: &[u8] = b"Weapons are kept faster.\0";

struct PatchRange<'a> {
    sec_addr: u32,
    start_index: usize,
    start_off: u32,
    end_off: u32,
    guard_next_index: Option<usize>,
    entries: &'a [&'a str],
}

const SEC3_ARMOR_SKILL_DESCS: [&str; 311] = [
    "No Skills",
    "Doubles positive &\nnegative points on\nTorso armor.",
    "Negates Poison or\ndoubles Poison\ndamage.",
    "Negates Paralysis\nor doubles its\nduration.",
    "Negates Sleep or\ndoubles its\nduration.",
    "Halves, negates,\nor doubles Stun\nduration.",
    "Negates Mud and\nSnow status\neffects.",
    "Makes monsters\ntarget you less or\nmore often.",
    "Raises or lowers\nyour max Health\ngauge (+20/+50).",
    "Speeds or slows\nred Health gauge\nrecovery.",
    "Halves or doubles\nsharpness loss.\n~C05(Blademaster only)",
    "Extends weapon\nsharpness gauge.\n~C05(Blademaster only)",
    "Prevents weapon\nattacks bouncing.\n~C05(Blademaster only)",
    "Raises or lowers\nAffinity (+10-30%\nor -5-15%).",
    "Speeds or slows\nWhetstone use.\n~C05(Blademaster only)",
    "Less or more guard\nknockback & chip.\n~C05(Blademaster only)",
    "Guards normally\nunblockable hits.\n~C05(Blademaster only)",
    "Auto-guards when\nweapon is drawn.\n~C05(Blademaster only)",
    "Speeds or slows\nreloads & coatings\n~C05(Gunner only)",
    "Reduces or raises\nBowgun shot recoil.\n~C05(Bowgun only)",
    "Boosts Normal S &\nRapid Bow (+10%).\n~C05(Gunner only)",
    "Boosts Pierce S &\nPierce Bow (+10%).\n~C05(Gunner only)",
    "Boosts Pellet S &\nSpread Bow power.\n~C05(Gunner only)",
    "Lets Bowguns load\nall Normal S.\n~C05(Bowgun only)",
    "Lets Bowguns load\nPierce S.\n~C05(Bowgun only)",
    "Lets Bowguns load\nPellet S.\n~C05(Bowgun only)",
    "Lets Bowguns load\nCrag S.\n~C05(Bowgun only)",
    "Lets Bowguns load\nClust S.\n~C05(Bowgun only)",
    "Raises or lowers\nAbnormal Status\nbuildup (10-20%).",
    "Raises or lowers\nall Elemental\ndamage (10%).",
    "Boosts bomb power\n(+30%) & sets bomb\ncombines to 100%.",
    "Halves, negates,\nor speeds Stamina\ngauge decay.",
    "Boosts meat\nStamina or adds\nStamina to items.",
    "Raises or lowers\nAttack power\n(S/M/L: 10/15/20).",
    "Raises or lowers\nDefense\n(S/M/L).",
    "25% chance to take\nless or more\nattack damage.",
    "Blocks weak or\nall monster roars\n(Earplugs/HG).",
    "Prevents items\nfrom being stolen\nby monsters.",
    "Shares certain\nused items with\nnearby allies.",
    "Faster movement\nand fewer drops\nwhen carrying.",
    "Raises or lowers\nFire Resistance\n(+5/+10/-10).",
    "Raises or lowers\nWater Resistance\n(+5/+10/-10).",
    "Raises or lowers\nThunder Resistance\n(+5/+10/-10).",
    "Raises or lowers\nIce Resistance\n(+5/+10/-10).",
    "Raises or lowers\nDragon Resistance\n(+5/+10/-10).",
    "Negates or worsens\nHeat & Lava HP\ndrain.",
    "Negates or worsens\nCold Stamina\ndrain.",
    "Negates weak or\nall monster wind\npressure.",
    "Increases or\ndecreases gather\n& mine yield.",
    "Speeds up carving,\ngathering, mining,\n& bug catching.",
    "Lowers or raises\ntool breakage rate\n(Pick/Net/Flute).",
    "Raises or lowers\nquest reward\nslot chances.",
    "Shows monster info\nor permanently\ntracks on map.",
    "Raises or lowers\nhealing from items\n(+25% / -25%).",
    "Raises or lowers\nitem combination\nsuccess rate.",
    "Always yields max\nquantity when\ncombining ammo.",
    "Extends or cuts\ninvulnerability\nduring evades.",
    "Boosts Def (+45)\n& Atk (1.3x) at\n40% HP or lower.",
    "Extends or cuts\nconsumed item\neffect durations.",
    "Halves or doubles\nStamina drain on\nsprints & climbs.",
    "Adds +1 Bowgun\nclip, Bow charge,\n& Gunlance shell.",
    "Decreases or\nincreases Bowgun\nshot deviation.",
    "Speeds or slows\neating meat and\ndrinking items.",
    "Grants 1 extra\ncarve & prevents\ncarve knockback.",
    "Negates staggering\nfrom monster\nground tremors.",
    "Increases distance\ncovered by evade\nrolls and hops.",
    "Grants +100% Aff\non draw attacks.\n~C05(Blademaster only)",
    "Fast trap setup &\n100% trap & Tranq\nBomb combines.",
    "Cuts evade & guard\nStamina cost by\n25% or 50%.",
    "Grants bonus item\nrewards when\ncapturing.",
    "Map icon blinks\nwhen a monster can\nbe captured.",
    "Speeds or slows\nweapon charges &\ngauges (20%).",
    "Adds KO & Exhaust\nto draw hits.\n~C05(Blademaster only)",
    "Negates Fire,\nWater, Thunder, &\nIce Blights.",
    "Boosts Attack and\nDefense each time\nyou faint (max 2).",
    "Adds +1 shot to\nBowgun Rapid Fire.\n~C05(Bowgun only)",
    "100% Dung Bomb\ncombines & faster\nmonster escapes.",
    "Negates Soiled\nstatus so you can\nstill use items.",
    "Lets Bows equip\nPoison Coating.\n~C05(Bow only)",
    "Lets Bows equip\nParalysis Coating.\n~C05(Bow only)",
    "Lets Bows equip\nSleep Coating.\n~C05(Bow only)",
    "Lets Bows equip\nPower Coating.\n~C05(Bow only)",
    "Lets Bows equip\nClose-Range Coat.\n~C05(Bow only)",
    "Extends Hunting\nHorn melodies &\nprotects flutes.",
    "Boosts Gunlance\nshots/WF, Crag,\nCannon & Ballista.",
    "+30-50% Aff & less\nStamina drain on\ndamage or 5 min.",
    "Easier fishing,\nperfect BBQ, and\nfull map revealed.",
    "Negates Defense\nDown status\neffects.",
    "Raises or lowers\nFire damage & Fire\nS power (10-20%).",
    "Raises or lowers\nWater damage &\nWater S (10-20%).",
    "Raises or lowers\nThunder damage &\nThunder S.",
    "Raises or lowers\nIce damage & Ice S\npower (10-20%).",
    "Raises or lowers\nDragon damage &\nDragon S power.",
    "Lets Bowguns load\nSlicing S ammo.\n~C05(Bowgun only)",
    "Lets Bows equip\nExhaust Coating.\n~C05(Bow only)",
    "+50% Affinity when\nhitting weak spots\n(45+ hitzone).",
    "Deals 1.3x damage\nto breakable\nmonster parts.",
    "Increases KO stun\nbuildup on heads\nby 10%.",
    "Increases Exhaust\nbuildup to fatigue\nmonsters faster.",
    "Increases weapon\nsheathing speed.",
    "Raises or lowers\nyour Stamina\nrecovery rate.",
    "No Skills",
    "Prevents Poison.",
    "Doubles Poison damage.",
    "Prevents Paralysis.",
    "Doubles Paralysis duration.",
    "Prevents Sleep.",
    "Doubles Sleep duration.",
    "Halves Stun duration.",
    "Prevents Stun.",
    "Doubles Stun duration.",
    "Prevents Mud & Snow status.",
    "Monsters target you less often.",
    "Monsters target you more often.",
    "Increases max Health by 20.",
    "Increases max Health by 50.",
    "Decreases max Health by 10.",
    "Decreases max Health by 30.",
    "Speeds up recovery of the red\nportion of the Health gauge.",
    "Greatly speeds up recovery of the\nred portion of the Health gauge.",
    "Slows down recovery of the red\nportion of the Health gauge.",
    "Greatly slows recovery of the red\nportion of the Health gauge.",
    "Halves weapon sharpness loss.",
    "Doubles weapon sharpness loss.",
    "Extends weapon sharpness gauge\nby one tier.",
    "Prevents attacks from bouncing.",
    "Raises weapon Affinity by 10%.",
    "Raises weapon Affinity by 20%.",
    "Raises weapon Affinity by 30%.",
    "Lowers weapon Affinity by 5%.",
    "Lowers weapon Affinity by 10%.",
    "Lowers weapon Affinity by 15%.",
    "Sharpens weapon in 1 Whetstone\nstroke instead of 4.",
    "Increases Whetstone sharpen\nstrokes from 4 to 5.",
    "Reduces guard knockback and\nstamina drain.",
    "Greatly reduces guard knockback,\nchip damage, and stamina drain.",
    "Increases guard knockback and\ndamage taken while guarding.",
    "Allows guarding normally\nunblockable attacks.",
    "Automatically guards attacks when\nyour weapon is drawn.",
    "Slightly speeds up Bowgun reloads\nand Bow coating changes.",
    "Speeds up Bowgun reloads.\nAuto-loads Bow coatings.",
    "Greatly speeds Bowgun reloads.\nAuto-loads Bow coatings.",
    "Slightly slows Bowgun reloads and\nBow coating changes.",
    "Slows Bowgun reloads and Bow\ncoating changes.",
    "Greatly slows Bowgun reloads and\nBow coating changes.",
    "Slightly reduces Bowgun recoil.",
    "Reduces Bowgun recoil.",
    "Greatly reduces Bowgun recoil.",
    "Slightly increases Bowgun recoil.",
    "Increases Bowgun recoil.",
    "Greatly increases Bowgun recoil.",
    "Boosts Normal S & Bow Rapid shot\npower by 10%.",
    "Boosts Pierce S & Bow Pierce shot\npower by 10%.",
    "Boosts Pellet S (+20%) & Bow\nSpread shot (+30%) power.",
    "Lets Bowguns load all Normal S.",
    "Lets Bowguns load Lv1 Pierce S.",
    "Lets Bowguns load all Pierce S.",
    "Lets Bowguns load Lv1 Pellet S.",
    "Lets Bowguns load all Pellet S.",
    "Lets Bowguns load Lv1 Crag S.",
    "Lets Bowguns load all Crag S.",
    "Lets Bowguns load Lv1 Clust S.",
    "Lets Bowguns load all Clust S.",
    "Boosts Abnormal Status buildup\nby 10% (+1 base).",
    "Boosts Abnormal Status buildup\nby 20% (+1 base).",
    "Reduces Abnormal Status buildup\nby 10%.",
    "Boosts all Elemental attack\ndamage by 10%.",
    "Reduces all Elemental attack\ndamage by 10%.",
    "Boosts bomb damage by 30% & sets\nbomb combine success to 100%.",
    "Halves max Stamina decay rate.",
    "Prevents max Stamina from\ndecaying over time.",
    "Speeds up max Stamina decay rate.",
    "Doubles max Stamina decay rate.",
    "Increases the max Stamina gained\nwhen eating meat.",
    "Consumed items have a chance to\nalso boost max Stamina.",
    "Increases Attack by +10.",
    "Increases Attack by +15.",
    "Increases Attack by +20.",
    "Decreases Attack by -10.",
    "Decreases Attack by -15.",
    "Decreases Attack by -20.",
    "Increases Defense by +15.",
    "Increases Defense by 3% + 20.",
    "Increases Defense by 7% + 25.",
    "Slightly lowers Defense.",
    "Moderately lowers Defense.",
    "Greatly lowers Defense.",
    "25% chance to cut incoming\nattack damage by 15%.",
    "25% chance to take extra damage\nfrom incoming attacks.",
    "Negates weak monster roars.",
    "Negates all monster roars.",
    "Prevents monsters from stealing\nyour items.",
    "Shares part of Herb, Antidote,\n& Seed effects with nearby allies.",
    "Shares Potion, Herb, Antidote, &\nSeed effects with nearby allies.",
    "Increases speed & prevents drops\nwhile carrying heavy items.",
    "Fire Res +5. Reduces Fireblight\nduration.",
    "Fire Res +10. Prevents\nFireblight.",
    "Fire Res -10. Worsens Fireblight\ndamage and duration.",
    "Water Res +5. Reduces\nWaterblight duration.",
    "Water Res +10. Prevents\nWaterblight.",
    "Water Res -10. Worsens\nWaterblight duration.",
    "Thunder Res +5. Reduces\nThunderblight duration.",
    "Thunder Res +10. Prevents\nThunderblight.",
    "Thunder Res -10. Worsens\nThunderblight duration.",
    "Ice Res +5. Reduces Iceblight\nduration.",
    "Ice Res +10. Prevents Iceblight.",
    "Ice Res -10. Worsens Iceblight\nduration.",
    "Dragon Res +5.",
    "Dragon Res +10.",
    "Dragon Res -10.",
    "Negates Health drain from Heat\nand Lava terrain.",
    "Heat & Lava drain Health faster.",
    "Negates Stamina drain from Cold.",
    "Cold drains Stamina faster.",
    "Negates weak monster wind blasts.",
    "Negates all monster wind blasts.",
    "Increases gathering & mining\nyields per spot.",
    "Greatly increases gathering &\nmining yields per spot.",
    "Reduces gathering & mining\nyields per spot.",
    "Speeds up carving, gathering,\nmining, and bug catching.",
    "Lowers breakage chance of Picks,\nNets, Boomerangs, & Flutes.",
    "Greatly lowers breakage rate of\nPicks, Nets, Boomerangs & Flutes.",
    "Raises breakage chance of Picks,\nNets, Boomerangs, & Flutes.",
    "Greatly raises breakage rate of\nPicks, Nets, Boomerangs & Flutes.",
    "Increases chance of extra\nrewards after clearing a quest.",
    "Greatly increases chance of\nextra rewards after a quest.",
    "Decreases chance of quest reward\nslots after clearing a quest.",
    "Greatly lowers chance of quest\nreward slots after a quest.",
    "Shows painted monster type,\nstatus, and facing on the map.",
    "Always shows all large monsters\non the map without Paintballs.",
    "Boosts healing from recovery\nitems by 25%.",
    "Reduces healing from recovery\nitems by 25%.",
    "Raises item combination success\nrate by 20%.",
    "Raises item combination success\nrate by 45%.",
    "Lowers item combination success\nrate by 10%.",
    "Lowers item combination success\nrate by 20%.",
    "Always yields max items when\ncombining Bowgun ammo.",
    "Extends invulnerability window\nwhen evading (0.33s).",
    "Greatly extends invulnerability\nwhen evading (0.40s).",
    "Shortens invulnerability window\nwhen evading (0.10s).",
    "Raises Defense by +45 when\nHealth is at 40% or lower.",
    "Attack x1.3 and Defense +45 when\nHealth is at 40% or lower.",
    "Lowers Attack and Defense when\nHealth is at 40% or lower.",
    "Extends effect duration of\nconsumed items (1.5x).",
    "Shortens effect duration of\nconsumed items (0.67x).",
    "Halves continuous Stamina drain\n(sprinting, Demon Mode, Bow).",
    "Doubles continuous Stamina drain\n(sprinting, Demon Mode, Bow).",
    "Adds +1 Bowgun clip capacity,\nBow charge level, & GL shell.",
    "Reduces Bowgun shot deviation.",
    "Greatly reduces Bowgun deviation.",
    "Increases Bowgun shot deviation.",
    "Greatly increases Bowgun shot\ndeviation.",
    "Speeds up eating meat.",
    "Greatly speeds up eating meat\nand drinking/using items.",
    "Slows down eating meat.",
    "Grants +1 extra carve & prevents\ncarve knockbacks.",
    "Negates staggering from monster\nground tremors.",
    "Increases dodge roll and hop\ntravel distance.",
    "Adds +100% Affinity to weapon\nunsheathing (draw) attacks.",
    "Places traps fast & sets trap/\nTranq Bomb combines to 100%.",
    "Cuts evade & guard Stamina cost\nby 25%.",
    "Cuts evade & guard Stamina cost\nby 50%.",
    "Increases Stamina drain when\nguarding and evading.",
    "Greatly increases Stamina drain\nwhen guarding and evading.",
    "Increases reward slots gained\nwhen capturing a monster.",
    "Greatly increases reward slots\ngained when capturing a monster.",
    "Monster map icon blinks white\nwhen ready to capture.",
    "Charges GS/Hammer/Bow & fills\nLS/SA/DB gauges 20% faster.",
    "Charges GS/Hammer/Bow & fills\nLS/SA/DB gauges 20% slower.",
    "Adds KO & Exhaust buildup to\nunsheathing (draw) attacks.",
    "Negates Fire, Water, Thunder, &\nIce Blights.",
    "Raises Atk +10%/20% & Def\n+15%/30% per faint (max 2).",
    "Adds 1 extra shot per Rapid Fire\nvolley on Light Bowguns.",
    "Makes monsters flee faster &\nsets Dung Bomb combines to 100%.",
    "Prevents Soiled status so you can\nstill use healing items.",
    "Lets Bows equip Poison Coating.",
    "Lets Bows equip Para Coating.",
    "Lets Bows equip Sleep Coating.",
    "Lets Bows equip Power Coating.",
    "Lets Bows equip C.Range Coating.",
    "Extends Hunting Horn melodies &\nreduces flute breakage chance.",
    "Boosts Gunlance/WF, Crag, Cannon\n& Ballista 10%; 90s WF cooldown.",
    "Boosts Gunlance/WF, Crag, Cannon\n& Ballista 20%; 90s WF cooldown.",
    "At 150 dmg or 5 min: +30% Aff &\n1/2 Stamina drain for 90 sec.",
    "At 150 dmg or 5 min: +50% Aff &\n1/4 Stamina drain for 90 sec.",
    "Easier fishing, perfect BBQ\ntiming, & reveals full quest map.",
    "Prevents Defense Down status.",
    "Boosts Fire weapon & Fire S\ndamage by 10%.",
    "Boosts Fire weapon & Fire S\ndamage by 20%.",
    "Reduces Fire weapon & Fire S\ndamage by 10%.",
    "Boosts Water weapon & Water S\ndamage by 10%.",
    "Boosts Water weapon & Water S\ndamage by 20%.",
    "Reduces Water weapon & Water S\ndamage by 10%.",
    "Boosts Thunder weapon & Thunder S\ndamage by 10%.",
    "Boosts Thunder weapon & Thunder S\ndamage by 20%.",
    "Reduces Thunder weapon & Thunder\nS damage by 10%.",
    "Boosts Ice weapon & Ice S damage\nby 10%.",
    "Boosts Ice weapon & Ice S damage\nby 20%.",
    "Reduces Ice weapon & Ice S\ndamage by 10%.",
    "Boosts Dragon weapon & Dragon S\ndamage by 10%.",
    "Boosts Dragon weapon & Dragon S\ndamage by 20%.",
    "Reduces Dragon weapon & Dragon S\ndamage by 10%.",
    "Lets Bowguns load Slicing S.",
    "Lets Bows equip Exhaust Coating.",
    "+50% Affinity when striking a\nmonster weak point (45+ hitzone).",
    "Deals 1.3x part-break damage.\n(Does not increase HP damage.)",
    "Boosts KO (stun) buildup on\nmonster heads by 10%.",
    "Boosts Exhaust buildup to tire\nout monsters faster.",
    "Speeds up weapon sheathing.",
    "Speeds up Stamina recovery.",
    "Slows down Stamina recovery.",
];

const SEC0_COMRADE_SKILL_DESCS: [&str; 52] = [
    "Plays a flute that boosts Attack\nfor both Hunter and Comrades.",
    "Plays a flute that boosts Defense\nfor both Hunter and Comrades.",
    "Plays a flute that cures Poison\nand Soiled status for the party.",
    "Plays a flute that restores a\nsmall amount of party Health.",
    "Plays a flute that restores a\nmoderate amount of party Health.",
    "Boosts Comrade elemental attacks.\n~C05(Fire/Water/Thunder/Ice/Dragon)",
    "Adds ~C05POISON~C00 buildup to Comrade\nmelee and boomerang attacks.",
    "Adds ~C05PARALYSIS~C00 buildup to Comrade\nmelee and boomerang attacks.",
    "Adds ~C05SLEEP~C00 buildup to Comrade\nmelee and boomerang attacks.",
    "Boosts Comrade status buildup.\n~C05(Sleep, Paralysis, Poison)~C00",
    "Comrade recovers faster from\nSnowman and Mud status.",
    "Grants Comrade immunity to\nPoison.",
    "Grants Comrade immunity to\nmonster wind pressure.",
    "Grants Comrade immunity to\nmonster roars.",
    "Grants Comrade immunity to both\nwind pressure and roars.",
    "Slightly raises Comrade Attack.",
    "Greatly raises Comrade Attack.\n(Better than Attack Up S)",
    "Slightly raises Comrade Defense.",
    "Greatly raises Comrade Defense.\n(Better than Defense Up S)",
    "Moderately raises Comrade Health.",
    "Greatly raises Comrade Health.\n(Better than Health Up S)",
    "Increases Comrade guard chance.",
    "Greatly increases Comrade guard\nchance. (Better than Guard Up S)",
    "Increases Comrade Affinity by 10%.",
    "Allows Comrade attacks to steal\nitems from monsters.",
    "Allows Comrade to place Shock\nTraps during hunts.",
    "Turns Barrel Bombs into Felvine\nBombs that attract Felynes.",
    "Grants a chance to place a\nLarge Barrel Bomb instead of S.",
    "Increases Comrade bomb damage.",
    "Reduces Comrade bomb damage dealt\nto allies.",
    "Extends Comrade boomerang range.",
    "Comrade boomerangs hit multiple\ntimes (pierce).",
    "Boosts Cannon and Ballista damage.",
    "Comrade gets up faster after\nbeing knocked down.",
    "Boosts Comrade Atk & Def each time\nit faints (stacks up to 7 times).",
    "Greatly boosts Atk & Def (1.5x),\nbut Comrade cannot respawn.",
    "Comrade ~C05Fire~C00 Resistance +20.",
    "Comrade ~C05Water~C00 Resistance +20.",
    "Comrade ~C05Thunder~C00 Resistance +20.",
    "Comrade ~C05Ice~C00 Resistance +20.",
    "Comrade ~C05Dragon~C00 Resistance +20.",
    "Comrade gains +10 Res to all\n~C05(Fire/Water/Thunder/Ice/Dragon)~C00",
    "Comrade senses and pings large\nmonster positions on your map.",
    "Comrade gathers resources 20%\nfaster.",
    "Shortens Comrade underground\nrecovery time after fainting.",
    "Comrade skips gathering to focus\non combat, boosting its Attack.",
    "Boosts effort & skips slacking,\nbut reduces max Health by 25%.",
    "Comrade gradually regenerates\nHealth while resting.",
    "When one Comrade plays a flute,\nthe other often plays along.",
    "When one Comrade places a trap,\nthe other sets a Large Bomb.",
    "Comrade stops slacking if its\npartner is under attack.",
    "When one Comrade falls, the other\ngains +30 Attack and +30 Defense.",
];

const SEC0_KITCHEN_SKILL_DESCS: [&str; 70] = [
    "No Skills",
    "50% chance for +1 bonus carve\non monsters & tails.",
    "25% chance for +1 bonus carve\non monsters & tails.",
    "Boosts Flute heals & assures\nAntidote/Bitterbug combines.",
    "Reduces Stamina drain when\nguarding and evading.",
    "Upgrades placed Large Barrel\nBombs into Mega Barrel Bombs.",
    "Increases Abnormal Status\nbuildup (Poison/Para/Sleep).",
    "25% chance to cut incoming\nattack damage by 30%.",
    "12.5% chance to cut incoming\nattack damage by 30%.",
    "Lowers breakage chance of\nFlutes and Hunting Horns.",
    "Lowers breakage chance of\nPickaxes and Bug Nets.",
    "Maximizes how many times you\ncan talk to the Veggie Elder.",
    "Raises item combination success\nrate by +20%.",
    "Raises item combination success\nrate by +10%.",
    "Sometimes grants extra gathers\nat resource nodes.",
    "Boosts Normal S & Bow Rapid\nshot power by 10%.",
    "Greatly raises chance of extra\nquest reward slots.",
    "Raises chance of extra quest\nreward slots.",
    "1.35x Attack & 1.5x Defense\nwhen Health is 10 HP or less.",
    "Halves sharpness lost when an\nattack bounces off a part.",
    "Halves Stamina drain during a\npanic run away from monsters.",
    "Boosts Stone, Boomerang, &\nThrowing Knife damage.",
    "Prevents flinching when spotted\nby a large monster.",
    "Halves Stamina drain & keeps\ncarried items on minor hits.",
    "Prevents flinching or dropping\ncarried items on minor hits.",
    "Makes large monsters spawn with\nless HP more often.",
    "Guarantees starting in a hidden\narea on High-Rank quests.",
    "Increases Yukumo Points earned\nwhen completing a quest.",
    "Greatly extends invulnerability\nwhen getting up after a hit.",
    "Extends invulnerability window\nwhen getting up after a hit.",
    "Boosts Bowgun/Bow power by 10%\nwith extra shot deviation.",
    "Greatly increases Kick damage.",
    "Increases Shadowbox gesture\nattack damage.",
    "Halves Stamina drain & prevents\nknockoff while climbing.",
    "Reduces Stamina drain while\nclimbing cliffs and vines.",
    "Prevents flinching & knockback\nwhile carving.",
    "Prevents heavy landing recovery\nwhen jumping from heights.",
    "Boosts Attack for a short time\nafter using the Dance gesture.",
    "Boosts your next attack right\nafter a hit bounces off.",
    "Keeps Hot Spring HP & Stamina\nbonuses even after fainting.",
    "Increases KO (stun) buildup on\nmonster heads by 10%.",
    "Increases Zenny money rewards\nfor completing quests.",
    "Extends Felvine Bomb effect &\nsets combines to 100%.",
    "Boosts Cannon, Ballista, Crag\nS, & Gunlance shell damage.",
    "Survive one lethal hit at 1 HP\nif Health is high enough.",
    "Makes monsters flee faster &\n100% Dung Bomb combine success.",
    "Halves duration of Defense Down\nand Elemental Res Down.",
    "Prevents damage taken from\nstanding on lava terrain.",
    "Makes it easier to break free\nwhen pinned by a monster.",
    "Reveals all large monsters on\nthe map briefly at quest start.",
    "Often reduces Whetstone\nsharpening strokes needed.",
    "Slightly increases Attack for\nthe quest.",
    "Moderately increases Attack for\nthe quest.",
    "Greatly increases Attack for\nthe quest.",
    "Slightly increases Defense for\nthe quest.",
    "Moderately increases Defense\nfor the quest.",
    "Greatly increases Defense for\nthe quest.",
    "Increases Fire Resistance by 5.",
    "Increases Water Res by 5.",
    "Increases Thunder Res by 5.",
    "Increases Ice Resistance by 5.",
    "Increases Dragon Res by 5.",
    "Lets you recover cleanly onto\nyour feet when sent flying.",
    "Guarantees a monster intrusion\non Unstable environments.",
    "Increases experience earned by\nFelyne Comrades after quests.",
    "Grants Attack +3 & Defense +10\nfor the first 10 min of quest.",
    "Deliveries arrive immediately\nin Supply Box at quest start.",
    "Prevents all Sleep effects\n(including the Base Camp bed).",
    "Always land on your feet when\nsent flying by attacks.",
    "Increases fish bite window and\nreeling ability during quests.",
];

/// Patches the NPJB40001 skill description container in guest RAM once loaded.
///
/// Returns `true` when the container matched the unpatched English signature and
/// was updated in place; subsequent calls short-circuit on the container sentinel.
pub fn maybe_patch_guest_memory(cpu: &CpuState, mem: &mut PspMemory) -> bool {
    if !cpu.is_portable_3rd_hd() {
        return false;
    }
    if mem.read_u32(CONTAINER_ADDR) != EXPECTED_HEADER[0] {
        return false;
    }
    for (i, &expected) in EXPECTED_HEADER.iter().enumerate() {
        if mem.read_u32(CONTAINER_ADDR + (i as u32) * 4) != expected {
            return false;
        }
    }

    let sentinel_off = mem.read_u32(SEC3_ADDR + QUICK_SHEATHE_INDEX * 4);
    let Some(sentinel_addr) = SEC3_ADDR.checked_add(sentinel_off) else {
        return false;
    };
    if mem.read_slice(sentinel_addr, QUICK_SHEATHE_ORIGINAL.len()) != Some(QUICK_SHEATHE_ORIGINAL) {
        return false;
    }

    let ranges = [
        PatchRange {
            sec_addr: SEC0_ADDR,
            start_index: 2164,
            start_off: 0x0ff6f,
            end_off: 0x10b42,
            guard_next_index: Some(2216),
            entries: &SEC0_COMRADE_SKILL_DESCS,
        },
        PatchRange {
            sec_addr: SEC0_ADDR,
            start_index: 2335,
            start_off: 0x11e24,
            end_off: 0x12c81,
            guard_next_index: Some(2405),
            entries: &SEC0_KITCHEN_SKILL_DESCS,
        },
        PatchRange {
            sec_addr: SEC3_ADDR,
            start_index: 1,
            start_off: 0x004e5,
            end_off: 0x041f9,
            guard_next_index: None,
            entries: &SEC3_ARMOR_SKILL_DESCS,
        },
    ];

    if !ranges.iter().all(|range| range_matches_layout(mem, range)) {
        return false;
    }
    for range in &ranges {
        apply_patch_range(mem, range);
    }
    true
}

fn range_matches_layout(mem: &PspMemory, range: &PatchRange<'_>) -> bool {
    if mem.read_u32(range.sec_addr + (range.start_index as u32) * 4) != range.start_off {
        return false;
    }
    if let Some(next_idx) = range.guard_next_index {
        if mem.read_u32(range.sec_addr + (next_idx as u32) * 4) != range.end_off {
            return false;
        }
    }
    let cap = (range.end_off - range.start_off) as usize;
    let needed: usize = range.entries.iter().map(|s| s.len() + 1).sum();
    needed <= cap && mem.is_valid_range(range.sec_addr + range.start_off, cap)
}

fn apply_patch_range(mem: &mut PspMemory, range: &PatchRange<'_>) {
    let mut cursor = range.start_off;
    for (i, text) in range.entries.iter().enumerate() {
        let table_addr = range.sec_addr + ((range.start_index + i) as u32) * 4;
        mem.write_u32(table_addr, cursor);
        mem.write_bytes(range.sec_addr + cursor, text.as_bytes());
        cursor += text.len() as u32;
        mem.write_u8(range.sec_addr + cursor, 0);
        cursor += 1;
    }
    if cursor < range.end_off {
        let pad_len = (range.end_off - cursor) as usize;
        let zeros = vec![0u8; pad_len];
        mem.write_bytes(range.sec_addr + cursor, &zeros);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visible_char_count(line: &str) -> usize {
        let mut count = 0usize;
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'~' && i + 3 < bytes.len() && bytes[i + 1] == b'C' {
                i += 4;
                continue;
            }
            count += 1;
            i += 1;
        }
        count
    }

    fn read_cstr(mem: &PspMemory, sec_addr: u32, index: usize) -> String {
        let off = mem.read_u32(sec_addr + (index as u32) * 4);
        let mut addr = sec_addr + off;
        let mut out = Vec::new();
        loop {
            let b = mem.read_u8(addr);
            if b == 0 {
                break;
            }
            out.push(b);
            addr += 1;
        }
        String::from_utf8(out).unwrap()
    }

    fn seed_synthetic_container(mem: &mut PspMemory) {
        for (i, &word) in EXPECTED_HEADER.iter().enumerate() {
            mem.write_u32(CONTAINER_ADDR + (i as u32) * 4, word);
        }
        mem.write_u32(SEC0_ADDR + 2164 * 4, 0x0ff6f);
        mem.write_u32(SEC0_ADDR + 2216 * 4, 0x10b42);
        mem.write_bytes(SEC0_ADDR + 0x10b42, b"AFTER_COMRADE\0");

        mem.write_u32(SEC0_ADDR + 2335 * 4, 0x11e24);
        mem.write_u32(SEC0_ADDR + 2405 * 4, 0x12c81);
        mem.write_bytes(SEC0_ADDR + 0x12c81, b"AFTER_KITCHEN\0");

        mem.write_u32(SEC3_ADDR + 4, 0x004e5);
        mem.write_u32(SEC3_ADDR + QUICK_SHEATHE_INDEX * 4, 0x04000);
        mem.write_bytes(SEC3_ADDR + 0x04000, QUICK_SHEATHE_ORIGINAL);
        mem.write_bytes(CONTAINER_ADDR + EXPECTED_HEADER[6], b"SEC4_UNTOUCHED\0");
    }

    #[test]
    fn descriptions_fit_textbox_and_byte_budgets() {
        for (idx, text) in SEC3_ARMOR_SKILL_DESCS.iter().enumerate() {
            assert!(!text.contains('\0'), "NUL byte in sec3 entry {idx}");
            let lines: Vec<&str> = text.split('\n').collect();
            if idx < 101 {
                assert!(lines.len() <= 5, "tree {idx} has too many lines: {text}");
                for line in lines {
                    assert!(
                        visible_char_count(line) <= 19,
                        "tree {idx} line too wide: {line}"
                    );
                }
            } else {
                assert!(lines.len() <= 3, "active {idx} has too many lines: {text}");
                for line in lines {
                    assert!(
                        visible_char_count(line) <= 34,
                        "active {idx} line too wide: {line}"
                    );
                }
            }
        }
        for (idx, text) in SEC0_COMRADE_SKILL_DESCS.iter().enumerate() {
            assert!(!text.contains('\0'), "NUL byte in comrade entry {idx}");
            let lines: Vec<&str> = text.split('\n').collect();
            assert!(lines.len() <= 3, "comrade {idx} has too many lines");
            for line in lines {
                assert!(visible_char_count(line) <= 35, "comrade {idx} too wide: {line}");
            }
        }
        for (idx, text) in SEC0_KITCHEN_SKILL_DESCS.iter().enumerate() {
            assert!(!text.contains('\0'), "NUL byte in kitchen entry {idx}");
            let lines: Vec<&str> = text.split('\n').collect();
            assert!(lines.len() <= 3, "kitchen {idx} has too many lines");
            for line in lines {
                assert!(visible_char_count(line) <= 31, "kitchen {idx} too wide: {line}");
            }
        }
        let sec3_bytes: usize = SEC3_ARMOR_SKILL_DESCS.iter().map(|s| s.len() + 1).sum();
        let comrade_bytes: usize = SEC0_COMRADE_SKILL_DESCS.iter().map(|s| s.len() + 1).sum();
        let kitchen_bytes: usize = SEC0_KITCHEN_SKILL_DESCS.iter().map(|s| s.len() + 1).sum();
        assert!(sec3_bytes <= (0x041f9 - 0x004e5) as usize);
        assert!(comrade_bytes <= (0x10b42 - 0x0ff6f) as usize);
        assert!(kitchen_bytes <= (0x12c81 - 0x11e24) as usize);
    }

    #[test]
    fn patches_synthetic_container_idempotently_without_touching_neighbors() {
        let mut cpu = CpuState::new();
        let mut mem = PspMemory::new();
        seed_synthetic_container(&mut mem);

        // Non-NPJB40001 builds must leave RAM untouched.
        assert!(!maybe_patch_guest_memory(&cpu, &mut mem));

        cpu.configure_disc("NPJB40001");
        assert!(maybe_patch_guest_memory(&cpu, &mut mem));
        assert!(!maybe_patch_guest_memory(&cpu, &mut mem));

        assert_eq!(read_cstr(&mem, SEC3_ADDR, 140), SEC3_ARMOR_SKILL_DESCS[139]);
        assert!(read_cstr(&mem, SEC3_ADDR, 140).contains("speeds up Bowgun"));
        assert_eq!(read_cstr(&mem, SEC3_ADDR, 309), "Speeds up weapon sheathing.");
        assert_eq!(read_cstr(&mem, SEC0_ADDR, 2164), SEC0_COMRADE_SKILL_DESCS[0]);
        assert_eq!(read_cstr(&mem, SEC0_ADDR, 2342), SEC0_KITCHEN_SKILL_DESCS[7]);
        assert_eq!(
            mem.read_slice(SEC0_ADDR + 0x10b42, 14),
            Some(b"AFTER_COMRADE\0".as_slice())
        );
        assert_eq!(
            mem.read_slice(SEC0_ADDR + 0x12c81, 14),
            Some(b"AFTER_KITCHEN\0".as_slice())
        );
        assert_eq!(
            mem.read_slice(CONTAINER_ADDR + EXPECTED_HEADER[6], 15),
            Some(b"SEC4_UNTOUCHED\0".as_slice())
        );
    }
}
