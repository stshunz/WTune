#include "../worker.h"
#include <string.h>
#define TSF_IMPLEMENTATION
#define TSF_NO_STDIO
#include "tsf.h"
#define TML_IMPLEMENTATION
#define TML_NO_STDIO
#include "tml.h"
#include "wt_bank.h"

int main(void){
    uint32_t n,len;
    uint8_t* d=input(&n);
    memcpy(&len,d,4);
    if(len<14 || len>n-4 || memcmp(d+4,"MThd",4) || d[12] || d[13]>1 || (d[16]&128))return 2;
    tml_message* m=tml_load_memory(d+4,len);
    if(!m)return 2;
    tsf* bank=n==len+4?tsf_load_memory(builtin,sizeof builtin):tsf_load_memory(d+4+len,n-4-len);
    if(!bank || !tsf_set_max_voices(bank,128))return 2;
    tsf_set_output(bank,TSF_STEREO_INTERLEAVED,44100,-5);
    for(int i=0;i<16;i++)tsf_channel_set_presetnumber(bank,i,0,i==9);
    unsigned ms=0;int notes=0;
    tml_get_info(m,NULL,NULL,&notes,NULL,&ms);
    if(!notes || ms>86400000)return 2;
    uint32_t frames=((uint64_t)ms+1000)*441/10;
    output(&frames,4);
    short buf[2048];
    for(uint32_t pos=0;pos<frames;){
        while(m && (uint64_t)m->time*441/10<=pos){
            int c=m->channel;
            switch(m->type){
              case TML_PROGRAM_CHANGE:tsf_channel_set_presetnumber(bank,c,m->program,c==9);break;
              case TML_NOTE_ON:tsf_channel_note_on(bank,c,m->key,m->velocity/127.f);break;
              case TML_NOTE_OFF:tsf_channel_note_off(bank,c,m->key);break;
              case TML_PITCH_BEND:tsf_channel_set_pitchwheel(bank,c,m->pitch_bend);break;
              case TML_CONTROL_CHANGE:tsf_channel_midi_control(bank,c,m->control,m->control_value);break;
            }
            m=m->next;
            if(!m)tsf_note_off_all(bank);
        }
        uint32_t next=m?(uint64_t)m->time*441/10:frames;
        uint32_t count=next-pos>1024?1024:next-pos;
        tsf_render_short(bank,buf,count,0);
        output(buf,count*4);pos+=count;
    }
    return 0;
}
