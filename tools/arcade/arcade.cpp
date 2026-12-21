#include "worker.h"
#include "player/playera.hpp"
#include "player/vgmplayer.hpp"
#include "player/droplayer.hpp"
#include "utils/MemoryLoader.h"
int main(){
    uint32_t n;
    auto data=input(&n);
    auto loader=MemoryLoader_Init(data,n);
    if(!loader || DataLoader_Load(loader)) return 3;
    PlayerA player;
    player.RegisterPlayerEngine(new VGMPlayer);
    player.RegisterPlayerEngine(new DROPlayer);
    if(player.SetOutputSettings(44100,2,16,1024)) return 4;
    auto cfg=player.GetConfiguration();
    cfg.masterVol=0x10000;
    cfg.loopCount=2;
    cfg.fadeSmpls=0;
    cfg.endSilenceSmpls=0;
    cfg.pbSpeed=1.0;
    player.SetConfiguration(cfg);
    if(player.LoadFile(loader) || player.Start()) return 5;
    auto engine=player.GetPlayer();
    std::vector<PLR_DEV_INFO> devices;
    engine->GetSongDeviceInfo(devices);
    if(devices.empty()) return 6;
    for(const auto& d: devices)
        if(!d.smplRate && d.parentIdx==UINT32_MAX) return 7;
    uint32_t frames=engine->Tick2Sample(engine->GetTotalPlayTicks(2));
    output(&frames,4);
    uint32_t done=0;
    while(!frames || done<frames){
        int16_t pcm[2048]={};
        uint32_t count=frames && frames-done<1024 ? frames-done : 1024;
        auto bytes=player.Render(count*4,pcm);
        if(!bytes || bytes>sizeof pcm) break;
        output(pcm,bytes);
        done+=bytes/4;
        if(player.GetState() & PLAYSTATE_FIN) break;
    }
    _exit(0);
}
