import {useLayoutEffect} from "preact/hooks";

// A layout switch unmounts editors. Wait for them to save or discard their changes.
export const edits=new Set<()=>boolean>();
export const hasEdits=()=>[...edits].some(check=>check());

export function useEditing(check:()=>boolean){
  useLayoutEffect(()=>{
    edits.add(check);
    return ()=>{edits.delete(check)};
  },[check]);
}
