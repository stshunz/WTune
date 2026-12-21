// SPDX-License-Identifier: GPL-3.0-only
// WTPC v1, local audio only. Decode on demand; never cache the whole song.
#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/audio_fifo.h>
#include <libavutil/intreadwrite.h>
#include <libswresample/swresample.h>

#define RATE 44100
#define LIMIT 65536
static AVFormatContext *fmt;
static AVCodecContext *dec;
static AVPacket *pkt;
static AVFrame *frame;
static SwrContext *swr;
static AVAudioFifo *fifo;
static int stream, draining, done;
static int64_t duration, produced;
static const char *path;

static void put32(uint32_t n) {
    unsigned char b[4]; AV_WL32(b,n); fwrite(b,1,4,stdout);
}
static void put64(uint64_t n) {
    unsigned char b[8]; AV_WL64(b,n); fwrite(b,1,8,stdout);
}
static void text(const char *s) {
    size_t n=s?strlen(s):0;
    if(n>LIMIT)n=0;
    put32(n); if(n)fwrite(s,1,n,stdout);
}
static void tag(const char *name) {
    AVDictionaryEntry *e=av_dict_get(fmt->metadata,name,NULL,0);
    if(!e)e=av_dict_get(fmt->streams[stream]->metadata,name,NULL,0);
    text(e?e->value:NULL);
}
static void describe(void) {
    char name[96];
    const char *codec=dec->codec_id==AV_CODEC_ID_ALAC?"ALAC":dec->codec_id==AV_CODEC_ID_MP3?"MP3":"AAC";
    snprintf(name,sizeof name,"%s%s / %d Hz / %d ch",!strcmp(fmt->iformat->name,"aac")||!strcmp(codec,"MP3")?"":"M4A ",codec,dec->sample_rate,dec->ch_layout.nb_channels);
    text(name); tag("title");tag("album");tag("artist");text("");
    put64(duration>0?(uint64_t)duration:UINT64_MAX); put64(UINT64_MAX);putchar(0);
}
static void close_track(void) {
    av_frame_free(&frame);av_packet_free(&pkt);swr_free(&swr);
    if(fifo)av_audio_fifo_free(fifo);
    fifo=NULL;
    avcodec_free_context(&dec);avformat_close_input(&fmt);
}
static int open_track(void) {
    draining=done=0;duration=produced=0;
    AVDictionary *opts=NULL;
    av_dict_set(&opts,"protocol_whitelist","file",0);
    av_dict_set(&opts,"enable_drefs","0",0);
    int rc=avformat_open_input(&fmt,path,NULL,&opts);
    av_dict_free(&opts);
    if(rc<0||avformat_find_stream_info(fmt,NULL)<0)return -1;
    const AVCodec *codec=NULL;
    stream=av_find_best_stream(fmt,AVMEDIA_TYPE_AUDIO,-1,-1,&codec,0);
    if(stream<0||!codec)return -1;
    AVStream *st=fmt->streams[stream];
    dec=avcodec_alloc_context3(codec);
    if(!dec||avcodec_parameters_to_context(dec,st->codecpar)<0)return -1;
    dec->pkt_timebase=st->time_base;
    if(avcodec_open2(dec,codec,NULL)<0||dec->sample_rate<1000||dec->sample_rate>768000||
       dec->ch_layout.nb_channels<1||dec->ch_layout.nb_channels>32)return -1;
    if(st->duration>0)duration=av_rescale_q(st->duration,st->time_base,(AVRational){1,RATE});
    else if(fmt->duration>0)duration=av_rescale(fmt->duration,RATE,AV_TIME_BASE);
    pkt=av_packet_alloc();frame=av_frame_alloc();
    fifo=av_audio_fifo_alloc(AV_SAMPLE_FMT_S16,2,8192);
    return pkt&&frame&&fifo?0:-1;
}
static int convert(AVFrame *f) {
    if(!swr){
        if(!f)return 0;
        AVChannelLayout stereo=AV_CHANNEL_LAYOUT_STEREO;
        if(f->sample_rate<1000||f->sample_rate>768000 ||
           swr_alloc_set_opts2(&swr,&stereo,AV_SAMPLE_FMT_S16,RATE,&f->ch_layout,
              f->format,f->sample_rate,0,NULL)<0||swr_init(swr)<0)return -1;
    }
    int cap=swr_get_out_samples(swr,f?f->nb_samples:0);
    if(cap<=0||cap>1048576)return cap==0?0:-1;
    uint8_t *buf=av_malloc((size_t)cap*4);
    if(!buf)return -1;
    int n=swr_convert(swr,&buf,cap,f?(const uint8_t**)f->extended_data:NULL,f?f->nb_samples:0);
    // Trim encoder padding on MP4 timelines, never truncate estimated ADTS lengths.
    if(n>0&&duration>0&&strstr(fmt->iformat->name,"mov") && produced+n>duration)
        n=produced<duration?(int)(duration-produced):0;
    void *planes[]={buf};
    if(n>0&&av_audio_fifo_write(fifo,planes,n)!=n)n=-1;
    av_free(buf);
    if(n>0)produced+=n;
    return n;
}
static int fill(int requested) {
    while(!done&&av_audio_fifo_size(fifo)<requested){
        int rc=avcodec_receive_frame(dec,frame);
        if(rc==0){
            int n=convert(frame);av_frame_unref(frame);
            if(n<0)return -1;
        }else if(rc==AVERROR_EOF){
            int n;
            do{n=convert(NULL);}while(n>0);
            if(n<0)return -1;
            done=1;
        }else if(rc==AVERROR(EAGAIN)&&!draining){
            do{
                av_packet_unref(pkt);
                rc=av_read_frame(fmt,pkt);
            }while(rc>=0&&pkt->stream_index!=stream);
            if(rc<0&&rc!=AVERROR_EOF)return -1;
            draining=rc<0;
            rc=avcodec_send_packet(dec,draining?NULL:pkt);
            av_packet_unref(pkt);
            if(rc<0)return -1;
        }else return -1;
    }
    return av_audio_fifo_size(fifo);
}
int main(int argc,char **argv){
    if(argc!=3||strcmp(argv[1],"--wtune-pcm-v1")||argv[2][0]!='/')return 2;
    path=argv[2];av_log_set_level(AV_LOG_ERROR);
    if(open_track()<0||fill(1)<=0){
        fwrite("ERR1",1,4,stdout);text("Audio incompatible o dañado");close_track();return 1;
    }
    fwrite("WTP1",1,4,stdout);put32(1);put32(0);describe();
    static int16_t out[LIMIT*2];
    while(fflush(stdout)==0){
        int op=getchar();
        unsigned char b[4];
        if(op=='L'){putchar(0);continue;}
        if(op=='R'||op=='S'){
            if(op=='S'&&(fread(b,1,4,stdin)!=4||AV_RL32(b)!=0))break;
            close_track();
            if(open_track()<0||fill(1)<=0)break;
            if(op=='R')putchar('K');else describe();
            continue;
        }
        if(op!='P'||fread(b,1,4,stdin)!=4)break;
        unsigned n=AV_RL32(b);
        if(n>LIMIT)break;
        int available=fill(n);
        if(available<0)break;
        if((unsigned)available<n)n=available;
        void *planes[]={out};
        if(n&&av_audio_fifo_read(fifo,planes,n)!=(int)n)break;
        put32(n);if(fwrite(out,4,n,stdout)!=n)break;
    }
    close_track();return 0;
}
