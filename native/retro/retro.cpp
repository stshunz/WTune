#include "../worker.h"
#include <algorithm>
#include <string>
#include <vector>
#include <cstring>
#include <cmath>
#include <archive.h>
#include <archive_entry.h>
#include <libopenmpt/libopenmpt.hpp>
#include <adplug/adplug.h>
#include <adplug/emuopl.h>
#include <binstr.h>
#include <sidplayfp/sidplayfp.h>
#include <sidplayfp/SidTune.h>
#include <sidplayfp/SidTuneInfo.h>
#include <sidplayfp/SidInfo.h>
#include <sidplayfp/builders/resid.h>
#include "gme/gme/gme.h"
#include "atari/src/SndhRenderer.h"
extern "C" {
#include "asap/asap.h"
}
#include "nitro/Player.h"
#include "nitro/SDAT.h"
#include "nitro/INFOSection.h"
extern "C" {
#include "wsr/wsr_player.h"
extern short* sample_buffer;
int wt_mdx_init(); int wt_mdx_read(short*);
}
#include "msx/kss.h"
#include <xmp.h>
using namespace std;
static uint8_t *mdxBytes,*pdxBytes;
static unsigned mdxSize,pdxSize;
extern "C" FILE* wt_fopen(const char*name,const char*){
    if(!strcmp(name,"song.mdx"))return fmemopen(mdxBytes,mdxSize,"rb");
    return pdxSize?fmemopen(pdxBytes,pdxSize,"rb"):nullptr;
}
static int16_t pcm[2048];
#define check(ok) do {if(!(ok)){fprintf(stderr,"invalid %d\n",__LINE__);_exit(2);}}while(0)
static void mono(int count){
    for(int i=count-1;i>=0;i--)pcm[i*2+1]=pcm[i*2]=pcm[i];
    output(pcm,count*4);
}
// Send the complete index once. Wait for the chosen track before emulating.
struct Entry {
    uint32_t frames=0;
    char title[128]={},artist[128]={};
    Entry(string t="",string a="",double ms=0){
        if(ms>0 && ms<86400000)frames=uint32_t(ms*44.1+0.5);
        snprintf(title,sizeof title,"%s",t.c_str());
        snprintf(artist,sizeof artist,"%s",a.c_str());
    }
};
static_assert(sizeof(Entry)==260);
using Index=vector<Entry>;
static unsigned choose(const Index& v,unsigned first=0){
    uint32_t count=v.size(),id;
    check(count && count<=1024);
    if(first>=count)first=0;
    output(&count,4);output(&first,4);output(v.data(),count*sizeof(Entry));
    check(fread(&id,4,1,stdin)==1 && id<count);
    return id;
}
struct Files: CFileProvider {
    uint8_t *d; unsigned n; string name;
    uint8_t*bank=nullptr;unsigned bankSize=0;
    Files(uint8_t*p,unsigned s,string f):d(p),n(s),name(f){}
    binistream *open(string f)const override{
        if(f!=name && !bank)return nullptr;
        auto *b=f==name?new binisstream(d,n):new binisstream(bank,bankSize);
        b->setFlag(binio::BigEndian,false);b->setFlag(binio::FloatIEEE);
        return b;
    }
    void close(binistream*b)const override{delete b;}
};
static Music_Emu* load(const void*d,int n){
    Music_Emu*m=nullptr;
    check(!gme_open_data(d,n,&m,44100));return m;
}
static Entry song(Music_Emu*m,int i){
    gme_info_t*t=nullptr;check(!gme_track_info(m,&t,i));
    Entry e(*t->song?t->song:t->game,t->author,t->length);
    gme_free_info(t);return e;
}
static void play(Music_Emu*m,int i){
    check(!gme_start_track(m,i));
    while(!gme_track_ended(m) && !gme_play(m,2048,pcm))output(pcm,sizeof pcm);
}
static void decode(string engine,string file,uint8_t*d,unsigned n){
    Index v;
    if(engine=="xmp"){
        auto ctx=xmp_create_context();check(ctx);
        check(xmp_load_module_from_memory(ctx,d,n)==0 && !xmp_start_player(ctx,44100,0));
        xmp_module_info info{};xmp_get_module_info(ctx,&info);
        check(info.num_sequences>0 && info.num_sequences<=256);
        for(int i=0;i<info.num_sequences;i++)v.emplace_back(info.mod->name,"",info.seq_data[i].duration);
        auto id=choose(v);
        if(id)xmp_set_position(ctx,info.seq_data[id].entry_point);
        while(xmp_play_buffer(ctx,pcm,4096,1)==0)output(pcm,4096);
        return;
    }
    if(engine=="msx"){
        uint32_t len;memcpy(&len,d,4);
        check(len>=16 && len<=65535 && len+4<n);
        auto*driver=d+4+len;auto size=n-4-len;
        check(size>256);
        d+=4;
        if(file=="song.mgs")check(!KSS_set_mgsdrv(driver,size));
        else if(file=="song.bgm")check(!KSS_set_kinrou(driver,size));
        else if(file=="song.mbm")check(!KSS_set_mbmdrv(driver,size));
        else if(file=="song.opx")check(!KSS_set_opxdrv(driver,size));
        else if(KSS_isMPK103data(d,len))check(!KSS_set_mpk103(driver,size));
        else check(!KSS_set_mpk106(driver,size));
        auto*k=KSS_bin2kss(d,len,file.c_str());check(k && k->data);
        auto*m=load(k->data,k->size);choose(Index(1));play(m,0);return;
    }
    if(engine=="mdx"){
        check(n>=12);
        memcpy(&mdxSize,d,4);check(mdxSize>=8 && mdxSize<=n-4);
        mdxBytes=d+4;pdxBytes=mdxBytes+mdxSize;pdxSize=n-4-mdxSize;
        check(wt_mdx_init());choose(Index(1));
        int more;do{more=wt_mdx_read(pcm);output(pcm,sizeof pcm);}while(more);
    }else if(engine=="wsr"){
        check(n>=0x10000 && n<=16777216 && !memcmp(d+n-32,"WSRF",4));
        ROMSize=n;ROMBank=(n+65535)>>16;ROM=(uint8_t*)calloc(ROMBank,65536);
        check(ROM);memcpy(ROM,d,n);SampleRate=44100;
        Init_WSR();choose(Index(1));Reset_WSR(Get_FirstSong());
        sample_buffer=pcm;
        for(;;){Update_WSR(30720,441);output(pcm,441*4);}
    }else if(engine=="nitro"){
        check(n>=68);
        uint32_t seq;memcpy(&seq,d,4);
        vector<uint8_t> data(d+4,d+n);
        check(!memcmp(data.data(),"SDAT",4));
        PseudoFile f;f.data=&data;f.pos=24;
        f.pos=f.ReadLE<uint32_t>();INFOSection info;info.Read(f);
        vector<unsigned> ids;
        for(auto&kv:info.SEQrecord.entries){
            if(seq!=UINT32_MAX && kv.first!=seq)continue;
            ids.push_back(kv.first);v.emplace_back(seq==UINT32_MAX?"SSEQ "+to_string(kv.first):"");
        }
        check(!ids.empty());
        auto open=[&](unsigned i){f.pos=0;return make_unique<SDAT>(f,ids.at(i));};
        auto bank=open(0);auto id=choose(v);
        if(id)bank=open(id);
        Player player;player.sampleRate=44100;player.interpolation=INTERPOLATION_SINC;
        player.Setup(bank->sseq.get());player.Timer();
        vector<uint8_t> buf(4096);
        for(;;){player.GenerateSamples(buf,0,1024);output(buf.data(),4096);}
    }else
    if(engine=="gme"){
        auto*m=load(d,n);
        check(gme_track_count(m)<=1024);
        for(int i=0;i<gme_track_count(m);i++)v.push_back(song(m,i));
        play(m,choose(v,file=="song.nsf" && n>7?d[7]-1:0));
    }else if(engine=="rsn"){
        auto*a=archive_read_new();archive_read_support_format_rar(a);
        archive_read_support_format_rar5(a);
        check(archive_read_open_memory(a,d,n)==ARCHIVE_OK);
        vector<vector<uint8_t>> files;
        archive_entry*e;unsigned count=0;
        while(archive_read_next_header(a,&e)==ARCHIVE_OK){
            check(++count<=2048);
            auto size=archive_entry_size(e);
            if(size<66048 || size>262144)continue;
            vector<uint8_t>b(size);
            check(archive_read_data(a,b.data(),size)==size);
            if(memcmp(b.data(),"SNES-SPC700",11))continue;
            auto*m=load(b.data(),size);v.push_back(song(m,0));gme_delete(m);
            files.push_back(move(b));check(files.size()<=512);
        }
        archive_read_free(a);
        auto&b=files.at(choose(v));play(load(b.data(),b.size()),0);
    }else if(engine=="asap"){
        auto*a=ASAP_New();check(a && ASAP_Load(a,file.c_str(),d,n));
        auto*t=ASAP_GetInfo(a);
        for(int i=0;i<ASAPInfo_GetSongs(t);i++)
            v.emplace_back(ASAPInfo_GetTitle(t),ASAPInfo_GetAuthor(t),ASAPInfo_GetDuration(t,i));
        int id=choose(v,ASAPInfo_GetDefaultSong(t));
        check(ASAP_PlaySong(a,id,ASAPInfo_GetDuration(t,id)));
        bool one=ASAPInfo_GetChannels(t)==1;
        while(int k=ASAP_Generate(a,(uint8_t*)pcm,one?2048:4096,ASAPSampleFormat_S16_L_E)){
            check(k>0);if(one)mono(k/2);else output(pcm,k);
        }
    }else if(engine=="sndh"){
        auto*a=SndhRenderer::Create(d,n,44100);check(a);
        auto&t=a->AtariAudioRenderer::GetSongInfo();
        for(int i=1;i<=t.subsongCount;i++){
            v.emplace_back(t.musicName,t.musicAuthor);v.back().frames=a->GetSubsongDurationSample(i);
        }
        check(a->InitSubSong(choose(v,t.defaultSubsong-1)+1,true));
        for(;;){a->AudioRender(pcm,1024);mono(1024);}
    }else if(engine=="sid"){
        ReSIDBuilder b("WTune");sidplayfp a;SidTune s(d,n);
        check(s.getStatus());check(b.create(a.info().maxsids()));
        auto c=a.config();c.sidEmulation=&b;c.frequency=44100;c.playback=SidConfig::STEREO;
        check(a.config(c));auto*t=s.getInfo();
        check(t->songs()<=256);
        v.resize(t->songs(),Entry(t->infoString(0),t->infoString(1)));
        s.selectSong(1+choose(v,t->startSong()-1));check(a.load(&s));
        while(auto k=a.play(pcm,2048))output(pcm,2*k);
    }else if(engine=="opl"){
        CEmuopl opl(44100,true,true);Files f(d,n,file);
        if(file=="song.rol"){
            uint32_t len;memcpy(&len,d,4);check(len>4 && len<n-4);
            f.d=d+4;f.n=len;f.bank=d+4+len;f.bankSize=n-4-len;
        }
        auto*p=CAdPlug::factory(file,&opl,CAdPlug::players,f);
        check(p && p->getsubsongs()<=256);
        v.resize(max(1u,p->getsubsongs()),Entry(p->gettitle(),p->getauthor()));
        p->rewind(choose(v,p->getsubsong()));
        double frac=0;
        while(p->update()){
            double rate=p->getrefresh();check(rate>=1 && rate<=100000);
            frac+=44100/rate;int left=int(frac);frac-=left;
            while(left){int k=min(1024,left);opl.update(pcm,k);output(pcm,k*4);left-=k;}
        }
    }else if(engine=="mpt"){
        openmpt::module a(d,size_t(n));
        auto names=a.get_subsong_names();check(names.size()<=256);
        for(auto&name:names)v.emplace_back(name.empty()?a.get_metadata("title"):name,a.get_metadata("artist"));
        a.select_subsong(choose(v));
        while(auto k=a.read_interleaved_stereo(44100,1024,pcm))output(pcm,k*4);
    }
}
int main(int argc,char**argv){
    check(argc==3);uint32_t n;auto*d=input(&n);
    try{decode(argv[1],string("song.")+argv[2],d,n);}catch(const std::exception& e){fprintf(stderr,"%s\n",e.what());_exit(2);}
    _exit(0);
}
