import type {Terminal} from "@xterm/xterm";

type Watch = {
  tab:string; checkout:string; term:Terminal; status:(message:string)=>void;
  attached:boolean; seq:number; timer?:ReturnType<typeof setTimeout>;
};
type Frame = {ready:true}|{id:string;attached:true}|{id:string;error:string}|{id:string;data:string;closed:boolean};
const lost="Not connected. Trying again…";

// One transport per authenticated window. Reconnect by attaching again, never replaying input.
export class TerminalSocket {
  private socket:WebSocket|undefined;
  private ready=false;
  private watches=new Map<string,Watch>();
  private retry:ReturnType<typeof setTimeout>|undefined;
  private credentials:()=>{key:string;stream:string}|undefined;
  constructor(credentials:()=>{key:string;stream:string}|undefined) {this.credentials=credentials}

  disconnect(){
    clearTimeout(this.retry);
    this.ready=false;
    this.socket?.close();
    this.socket=undefined;
    for(const [id,w] of this.watches){
      if(w.timer){clearTimeout(w.timer);this.watches.delete(id);continue}
      w.attached=false;
      w.term.options.disableStdin=true;
      w.status(lost);
    }
  }

  connect(){
    const auth=this.credentials();
    if(!auth||this.socket||!this.watches.size)return;
    const socket=this.socket=new WebSocket("ws://"+location.host+"/api/terminals");
    socket.onopen=()=>{if(socket===this.socket)socket.send(JSON.stringify(auth))};
    socket.onclose=()=>{
      if(socket!==this.socket)return;
      this.disconnect();
      this.retry=setTimeout(()=>this.connect(),800);
    };
    socket.onmessage=e=>{
      if(socket!==this.socket)return;
      const frame:Frame=JSON.parse(e.data);
      if("ready" in frame){
        this.ready=true;
        for(const [id,w] of this.watches)if(!w.timer)this.attach(id,w);
        return;
      }
      const w=this.watches.get(frame.id);
      if(!w||w.timer)return;
      if("attached" in frame){
        w.seq=0;
        w.attached=true;
        w.term.reset();
        w.term.options.disableStdin=false;
        w.status("");
        this.send(frame.id,{op:"resize",seq:w.seq++,cols:w.term.cols,rows:w.term.rows});
      }else if("error" in frame||frame.closed){
        w.attached=false;
        w.term.options.disableStdin=true;
        w.status("error" in frame?frame.error:"Terminal detached");
      }else w.term.write(Uint8Array.from(atob(frame.data),c=>c.charCodeAt(0)));
    };
  }

  private send(id:string,action:object){
    if(this.ready&&this.socket?.readyState===WebSocket.OPEN)this.socket.send(JSON.stringify({id,...action}));
  }

  private attach(id:string,w:Watch){
    this.send(id,{op:"watch_terminal",tab:w.tab,checkout:w.checkout,cols:w.term.cols,rows:w.term.rows});
  }

  private drop(id:string){
    clearTimeout(this.watches.get(id)?.timer);
    this.watches.delete(id);
    this.send(id,{op:"unwatch_terminal"});
    if(!this.watches.size)this.disconnect();
  }

  watch(checkout:string,tab:string,term:Terminal,status:Watch["status"]){
    const id=crypto.randomUUID();
    const w:Watch={checkout,tab,term,status,attached:false,seq:0};
    term.options.disableStdin=true;
    this.watches.set(id,w);
    for(const [old,prior] of this.watches){
      if(prior.timer&&(prior.tab===tab||this.watches.size>8))this.drop(old);
    }
    if(this.ready)this.attach(id,w);else this.connect();
    const keys=term.onData(data=>{
      if(!w.attached)return;
      const bytes=new TextEncoder().encode(data);
      for(let i=0;i<bytes.length;i+=16384){
        this.send(id,{op:"write",seq:w.seq++,data:btoa(String.fromCharCode(...bytes.subarray(i,i+16384)))});
      }
    });
    const size=term.onResize(({cols,rows})=>{
      if(w.attached)this.send(id,{op:"resize",seq:w.seq++,cols,rows});
    });
    return ()=>{
      keys.dispose();size.dispose();
      w.timer=setTimeout(()=>this.drop(id),30000);
    };
  }
}
