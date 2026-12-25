import type {ComponentChildren} from "preact";
import {useErrorBoundary,useState,useEffect} from "preact/hooks";
import {failureText} from "../words.ts";

function Render({body}:{body:()=>ComponentChildren}){return <>{body()}</>}

export function SafePane({body}:{body:()=>ComponentChildren}){
  const [failure,reset]=useErrorBoundary();
  const [copy,say]=useState("");
  if(!failure)return <Render body={body}/>;
  const words=failureText({kind:"broken",error:failure instanceof Error?failure.message:"The pane could not be drawn."});
  return <div class="pane-state" role="alert">
    <p>{words}</p>
    <button class="b" onClick={()=>{say("");reset()}}>Try again</button>
    <button class="b" onClick={async()=>{
      try{await navigator.clipboard.writeText(words);say("Copied.")}
      catch{say("Select the message above to copy it.")}
    }}>Copy details</button>
    <span role="status">{copy}</span>
  </div>;
}

export function Opening({text}:{text:string}){
  const [late,show]=useState(false);
  useEffect(()=>{const id=window.setTimeout(()=>show(true),300);return ()=>clearTimeout(id)},[]);
  return late?<p class="pane-state" role="status">{text}</p>:null;
}
