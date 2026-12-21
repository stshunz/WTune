
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <stdbool.h>

#include "apu.h"
#include "snes.h"
#include "spc.h"
#include "dsp.h"
#include "statehandler.h"

// WTune 2026-12-21. Port-level boot handshake, no IPL ROM.
void wt_port(Apu *a, unsigned port, uint8_t value) {
  a->inPorts[port]=value;
  if(port || !a->upload) return;
  if(a->upload==1 && value!=0xcc) return;
  if(a->upload==2 && value==a->next) {
    a->ram[a->dest++]=a->inPorts[1];
    a->next++;
  } else {
    a->dest=a->inPorts[2] | ((uint16_t)a->inPorts[3]<<8);
    a->next=0;
    a->upload=a->inPorts[1] ? 2 : 0;
    if(!a->upload) {
      a->spc->resetWanted=false;
      a->spc->pc=a->dest;
      a->spc->sp=0xef;
      a->spc->a=a->spc->x=a->spc->y=0;
      a->spc->z=true;
    }
  }
  a->outPorts[0]=value;
}

static void apu_cycle(Apu* apu);

Apu* apu_init(Snes* snes) {
  Apu* apu = malloc(sizeof(Apu));
  apu->snes = snes;
  apu->spc = spc_init(apu, apu_spcRead, apu_spcWrite, apu_spcIdle);
  apu->dsp = dsp_init(apu);
  return apu;
}

void apu_free(Apu* apu) {
  spc_free(apu->spc);
  dsp_free(apu->dsp);
  free(apu);
}

void apu_reset(Apu* apu) {
  // TODO: hard reset for apu
  spc_reset(apu->spc, true);
  dsp_reset(apu->dsp);
  memset(apu->ram, 0, sizeof(apu->ram));
  apu->dspAdr = 0;
  apu->romReadable = false;
  apu->cycles = 0;
  memset(apu->inPorts, 0, sizeof(apu->inPorts));
  memset(apu->outPorts, 0, sizeof(apu->outPorts));
  apu->upload=1; apu->outPorts[0]=0xaa; apu->outPorts[1]=0xbb;
  for(int i = 0; i < 3; i++) {
    apu->timer[i].cycles = 0;
    apu->timer[i].divider = 0;
    apu->timer[i].target = 0;
    apu->timer[i].counter = 0;
    apu->timer[i].enabled = false;
  }
}

void apu_handleState(Apu* apu, StateHandler* sh) {
  sh_handleBools(sh, &apu->romReadable, NULL);
  sh_handleBytes(sh,
    &apu->dspAdr, &apu->inPorts[0], &apu->inPorts[1], &apu->inPorts[2], &apu->inPorts[3], &apu->inPorts[4],
    &apu->inPorts[5], &apu->outPorts[0], &apu->outPorts[1], &apu->outPorts[2], &apu->outPorts[3], NULL
  );
  sh_handleInts(sh, &apu->cycles, NULL);
  for(int i = 0; i < 3; i++) {
    sh_handleBools(sh, &apu->timer[i].enabled, NULL);
    sh_handleBytes(sh, &apu->timer[i].cycles, &apu->timer[i].divider, &apu->timer[i].target, &apu->timer[i].counter, NULL);
  }
  sh_handleByteArray(sh, apu->ram, 0x10000);
  // components
  spc_handleState(apu->spc, sh);
  dsp_handleState(apu->dsp, sh);
}

int apu_runCycles(Apu* apu, int wantedCycles) {
  int runCycles = 0;
  uint32_t startCycles = apu->cycles;
  while(runCycles < wantedCycles) {
    if(apu->upload) apu_cycle(apu); else spc_runOpcode(apu->spc);
    runCycles += (uint32_t) (apu->cycles - startCycles);
    startCycles = apu->cycles;
  }
  return runCycles;
}

static void apu_cycle(Apu* apu) {
  if((apu->cycles & 0x1f) == 0) {
    // every 32 cycles
    dsp_cycle(apu->dsp);
  }

  // handle timers
  for(int i = 0; i < 3; i++) {
    if(apu->timer[i].cycles == 0) {
      apu->timer[i].cycles = i == 2 ? 16 : 128;
      if(apu->timer[i].enabled) {
        apu->timer[i].divider++;
        if(apu->timer[i].divider == apu->timer[i].target) {
          apu->timer[i].divider = 0;
          apu->timer[i].counter++;
          apu->timer[i].counter &= 0xf;
        }
      }
    }
    apu->timer[i].cycles--;
  }

  apu->cycles++;
}

uint8_t apu_read(Apu* apu, uint16_t adr) {
  switch(adr) {
    case 0xf0:
    case 0xf1:
    case 0xfa:
    case 0xfb:
    case 0xfc: {
      return 0;
    }
    case 0xf2: {
      return apu->dspAdr;
    }
    case 0xf3: {
      return dsp_read(apu->dsp, apu->dspAdr & 0x7f);
    }
    case 0xf4:
    case 0xf5:
    case 0xf6:
    case 0xf7:
    case 0xf8:
    case 0xf9: {
      return apu->inPorts[adr - 0xf4];
    }
    case 0xfd:
    case 0xfe:
    case 0xff: {
      uint8_t ret = apu->timer[adr - 0xfd].counter;
      apu->timer[adr - 0xfd].counter = 0;
      return ret;
    }
  }
  if(apu->romReadable && adr >= 0xffc0) {
    return apu->ram[adr];
  }
  return apu->ram[adr];
}

void apu_write(Apu* apu, uint16_t adr, uint8_t val) {
  switch(adr) {
    case 0xf0: {
      break; // test register
    }
    case 0xf1: {
      for(int i = 0; i < 3; i++) {
        if(!apu->timer[i].enabled && (val & (1 << i))) {
          apu->timer[i].divider = 0;
          apu->timer[i].counter = 0;
        }
        apu->timer[i].enabled = val & (1 << i);
      }
      if(val & 0x10) {
        apu->inPorts[0] = 0;
        apu->inPorts[1] = 0;
      }
      if(val & 0x20) {
        apu->inPorts[2] = 0;
        apu->inPorts[3] = 0;
      }
      apu->romReadable = val & 0x80;
      break;
    }
    case 0xf2: {
      apu->dspAdr = val;
      break;
    }
    case 0xf3: {
      if(apu->dspAdr < 0x80) dsp_write(apu->dsp, apu->dspAdr, val);
      break;
    }
    case 0xf4:
    case 0xf5:
    case 0xf6:
    case 0xf7: {
      apu->outPorts[adr - 0xf4] = val;
      break;
    }
    case 0xf8:
    case 0xf9: {
      apu->inPorts[adr - 0xf4] = val;
      break;
    }
    case 0xfa:
    case 0xfb:
    case 0xfc: {
      apu->timer[adr - 0xfa].target = val;
      break;
    }
  }
  apu->ram[adr] = val;
}

uint8_t apu_spcRead(void* mem, uint16_t adr) {
  Apu* apu = (Apu*) mem;
  apu_cycle(apu);
  return apu_read(apu, adr);
}

void apu_spcWrite(void* mem, uint16_t adr, uint8_t val) {
  Apu* apu = (Apu*) mem;
  apu_cycle(apu);
  apu_write(apu, adr, val);
}

void apu_spcIdle(void* mem, bool waiting) {
  Apu* apu = (Apu*) mem;
  apu_cycle(apu);
}
