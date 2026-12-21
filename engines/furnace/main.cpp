#include "pch.h"
#include "ta-log.h"
#include "engine/engine.h"
#include "worker.h"
#include <cmath>

int main(int argc,char** argv){
    uint32_t len;
    auto raw=input(&len);
    initLog(stderr);
    if(len<18||argc!=3)return 2;
    auto file=new unsigned char[len];
    memcpy(file,raw,len);
    free(raw);
    auto e=new DivEngine;
    e->preInit(true);
    e->setAudio(DIV_AUDIO_DUMMY);
    e->setConf("audioRate",44100);
    e->setConf("audioChans",2);
    e->setConf("renderPoolThreads",0);
    if(!e->load(file,len,(String("music.")+argv[2]).c_str())||!e->init())return 3;
    auto& song=e->song;
    uint32_t count=song.subsong.size(),first=0;
    if(!count||count>128)return 4;
    output(&count,4);output(&first,4);
    auto& c=song.compatFlags;
    for(auto sub:song.subsong){
        sub->calcTimestamps(song.chans,song.grooves,c.jumpTreatment,c.ignoreJumpAtEnd,c.brokenSpeedSel,c.delayBehavior);
        auto t=sub->ts.totalTime;
        uint32_t frames=t.seconds>=0&&t.seconds<86400?t.seconds*44100u+uint64_t(t.micros)*441/10000:0;
        char tags[256]={0};
        snprintf(tags,128,"%s",sub->name.empty()?song.name.c_str():sub->name.c_str());
        snprintf(tags+128,128,"%s",song.author.c_str());
        output(&frames,4);output(tags,256);
    }
    uint32_t selected;
    if(fread(&selected,4,1,stdin)!=1||selected>=count)return 5;
    e->changeSongP(selected);
    e->play();e->setLoops(1);
    float left[1024],right[1024],*channels[2]={left,right};
    int16_t pcm[2048];
    while(e->isPlaying()){
        memset(left,0,sizeof left);memset(right,0,sizeof right);
        e->nextBuf(nullptr,channels,0,2,1024,true);
        for(int i=0;i<2048;i++){
            float v=channels[i&1][i>>1]*32767;
            pcm[i]=std::isfinite(v)?std::min(32767.f,std::max(-32768.f,v)):0;
        }
        output(pcm,sizeof pcm);
    }
    _exit(0);
}
void reportError(String text){fprintf(stderr,"%s\\n",text.c_str());}
