import type { Link } from "./link.ts";
import { createContext } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import type { FocusChoice, StoryAbout, FactoryRun } from "./wire.ts";

export const EditorContext=createContext<StoryAbout|undefined>(undefined);

export function FocusMenu({choices,choose,cancel}:{
  choices:FocusChoice[];choose:(mode:FocusChoice["mode"])=>void;cancel:()=>void;
}){
  const dialog=useRef<HTMLDialogElement>(null);
  useLayoutEffect(()=>{
    const el=dialog.current;
    el?.showModal();
    return ()=>el?.close();
  },[]);
  return <dialog class="offer-dialog" ref={dialog} aria-label="Focus on" onCancel={cancel}
    onClick={e=>{if(e.target===dialog.current)cancel()}}
    onKeyDown={e=>{
      if(!["ArrowDown","ArrowUp"].includes(e.key))return;
      e.preventDefault();
      const items=[...e.currentTarget.querySelectorAll("button")];
      const i=items.findIndex(item=>item===document.activeElement);
      items[(i+(e.key==="ArrowDown"?1:-1)+items.length)%items.length]?.focus();
    }}>
    <div class="offers">{choices.map(choice=><button key={choice.mode} onClick={()=>choose(choice.mode)}>
      {choice.name}<small>{choice.note}</small>
    </button>)}</div>
  </dialog>;
}

export function FocusQuestion({question,project,ask,up}:{
  question:NonNullable<FactoryRun["ask"]>;project:string;ask:Link["ask"];up:boolean;
}){
  const [pick,choose]=useState(question.options.find(o=>o.pick==="approve")?.pick);
  const [reason,type]=useState("");
  const [error,fail]=useState("");
  const [sent,note]=useState("");
  const field=useRef<HTMLTextAreaElement>(null);
  const choice=question.options.find(o=>o.pick===pick);
  async function answer(){
    if(!choice||sent||!up)return;
    if(choice.needs_reason&&!reason.trim()){
      fail("Say what should change first.");
      field.current?.focus();
      return;
    }
    note("Sending…");
    const reply=await ask("factory_answer",{project,question:question.key,pick:choice.pick,reason:choice.needs_reason?reason:""},crypto.randomUUID());
    if("error" in reply){fail(reply.error);note("");return}
    note("Answered");
  }
  return <>
    <div class="focus-strip decision">
      <strong title={question.question}>{question.question}</strong>
      <div role="group" aria-label="Answer">
        {question.options.map(o=><button key={o.pick} disabled={!!sent} aria-pressed={pick===o.pick}
          title={o.label+" · "+o.consequence} onClick={()=>{choose(o.pick);fail("")}}>
          {o.pick==="approve"?"Approve":o.pick==="send_back"?"Send back":o.label}
        </button>)}
      </div>
      <button class="b pri" disabled={!choice||!!sent||!up} onClick={()=>void answer()}>{sent||"Send answer"}</button>
    </div>
    {choice?.needs_reason&&<textarea ref={field} disabled={!!sent} aria-label="Reason" class="focus-reason" value={reason}
      placeholder="What should change?" onInput={e=>{type(e.currentTarget.value);fail("")}}/>}
    {error&&<div role="alert">{error}</div>}
  </>;
}
