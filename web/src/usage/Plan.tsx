import {useContext,useEffect,useState} from "preact/hooks";
import {Logo} from "../Marks.tsx";
import {Runs} from "../Runs.tsx";
import {Documents} from "../docs/Documents.tsx";
import type {Link} from "../link.ts";
import type {Calls,UsageAgent,UsageAnswer,UsageBy} from "../wire.ts";
import {agentSubtitle,BY_OPTIONS,cachePair,dayLabel,DAY_OPTIONS,fitsChoice,fmtClock,fmtTokens,fmtUsd,isCounting,
  isLimitHot,limitPercent,limitTimeText,rowLabel,sortAgents,totalTokens,type UsageDays} from "./usage.ts";
import "./plan.css";

function Bars({agent}:{agent:UsageAgent}){
  const now=new Date();
  return <>
    {agent.limits.map((l,i)=>{
      const pct=limitPercent(l);
      const resets=l.resets_at&&fmtClock(l.resets_at,now);
      return <div class="plan-bar" key={i} data-hot={isLimitHot(l)}>
        <span>{l.name}</span>
        {pct!==undefined?<><meter min={0} max={100} value={pct} aria-label={l.name}/><span>{Math.round(pct)}%</span></>:<span>Unknown</span>}
        <small>{l.reached?"Used up."+(resets?" Back at "+resets+".":""):limitTimeText(l,now)}</small>
      </div>;
    })}
    {!agent.limits.length&&<small>{agent.limits_why||"No limits reported"}</small>}
    {agent.ask_failed&&<small>{agent.ask_failed}</small>}
  </>;
}

export function PlanFoot({agent,close}:{agent:string;close:()=>void}){
  const frame=useContext(Runs),docs=useContext(Documents);
  const [plan,set]=useState<UsageAgent>();
  const [count,counts]=useState<Calls["used"]["result"]>();
  const thread=docs?.thread;
  const ask=frame?.ask;
  useEffect(()=>{
    if(!ask||!thread)return;
    let gone=false;
    void ask("limits",{agent,ask:false},crypto.randomUUID()).then(r=>{if(!gone)set("result" in r?r.result:undefined)});
    void ask("used",{thread}).then(r=>{if(!gone)counts("result" in r?r.result:undefined)});
    return ()=>{gone=true};
  },[ask,agent,thread?.agent,thread?.id,thread?.cwd]);
  if(!frame||!thread)return null;
  return <section class="plan-foot">
    <strong>Used of your plan</strong>
    {plan?.name===agent&&<Bars agent={plan}/>}
    {count?.input!=null&&count.output!=null&&<p>This thread: {fmtTokens(count.input)} in, {fmtTokens(count.output)} out</p>}
    <button type="button" onClick={()=>{close();frame.open({kind:"page",page:"usage"})}}>All usage ›</button>
  </section>;
}

export function Plan({ask}:{ask:Link["ask"]}){
  const [days,period]=useState<UsageDays>(30),[by,group]=useState<UsageBy>("agent");
  const [answer,set]=useState<UsageAnswer>();
  const [error,fail]=useState("");
  const [asking,check]=useState("");
  const [reload,refresh]=useState(0);
  useEffect(()=>{
    let gone=false,timer:number;
    async function read(){
      const r=await ask("usage",{days,by:[by]});
      if(gone)return;
      if("error" in r)return fail(r.error);
      set(r.result);
      if(r.result.asking||isCounting(r.result.counted))timer=window.setTimeout(read,1800);
    }
    void read();
    return ()=>{gone=true;clearTimeout(timer)};
  },[ask,days,by,reload]);
  async function limits(agent:string){
    if(asking)return;
    check(agent);fail("");
    const r=await ask("limits",{agent,ask:true},crypto.randomUUID());
    check("");
    if("error" in r)fail(r.error);
    else refresh(n=>n+1);
  }
  const result=fitsChoice(answer,days,by).rows?answer:undefined;
  const sums=totalTokens(result?.used??[]);
  const now=new Date();
  const label=BY_OPTIONS.find(o=>o.value===by)?.label;
  return <div class="around-sheet plan-sheet">
    <h2>Limits</h2>
    {error&&<p role="alert">{error} <button onClick={()=>{fail("");refresh(n=>n+1)}}>Retry</button></p>}
    {answer&&sortAgents(answer.agents).map(a=><section key={a.name}>
      <header><Logo agent={a.name}/><strong>{a.name}</strong> <small>{agentSubtitle(a)}</small>
        {answer.askable?.includes(a.name)&&<button disabled={!!asking||!!answer.asking} onClick={()=>void limits(a.name)}>
          {asking===a.name?"Asking…":"Ask"}</button>}
      </header>
      <Bars agent={a}/>
    </section>)}
    <header><h2>Used here</h2><div role="radiogroup" aria-label="Days">
      {DAY_OPTIONS.map(d=><label><input type="radio" name="days" checked={days===d} onChange={()=>period(d)}/>{dayLabel(d)}</label>)}
    </div></header>
    <div role="radiogroup" aria-label="By">
      {BY_OPTIONS.map(o=><label><input type="radio" name="by" checked={by===o.value} onChange={()=>group(o.value)}/>{o.label}</label>)}
    </div>
    {(!result||isCounting(result.counted))&&!error&&<p role="status">Counting usage…</p>}
    {result&&(!isCounting(result.counted)||result.used.length>0)&&<table>
      <caption>Usage by {label} · {dayLabel(days)}</caption>
      <thead><tr><th>{label}</th><th>Tokens in</th><th>Out</th><th class="cache">Read/write</th><th>At API rates</th></tr></thead>
      <tbody>{result.used.map((r,i)=>{
        const title=rowLabel(r,by,now);
        return <tr key={i}><th scope="row" title={title}>{title}</th><td>{fmtTokens(r.input)}</td><td>{fmtTokens(r.output)}</td>
          <td class="cache">{cachePair(r)}</td><td>{r.at_api_rates===undefined?"No price known":fmtUsd(r.at_api_rates)}</td></tr>;
      })}</tbody>
      <tfoot><tr><th>Total</th><td>{fmtTokens(sums.input)}</td><td>{fmtTokens(sums.output)}</td><td class="cache">{cachePair(sums)}</td>
        <td>{result.at_api_rates===undefined?"No price known":fmtUsd(result.at_api_rates)}</td></tr></tfoot>
    </table>}
    {result?.without&&<p>{result.without}</p>}
    <p>At API rates is what the tokens would cost at the makers' public prices. It is no bill.</p>
  </div>;
}
