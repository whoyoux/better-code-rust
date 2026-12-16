// Drive the tree through a real GPUI window, without providers or user data.
const {mkdtempSync,mkdirSync,writeFileSync,rmSync,statSync,copyFileSync}=require("node:fs");
const {join,resolve}=require("node:path");
const {execFileSync}=require("node:child_process");
const root=mkdtempSync(join(require("node:os").tmpdir(),"bc-tree-"));
try {
  const project=join(root,"project");
  mkdirSync(project);
  writeFileSync(join(project,"example.rs"),"fn main() {}\n");
  for (const [mode,lang] of [["menu","en"],["rename","pl"],["keyboard","pl"],["commit","en"]]) {
    const output=join(root,mode+".png");
    const env={...process.env,BETTER_CODE_DATA_DIR:join(root,"data"),BETTER_CODE_AGENTS_DIR:join(root,"agents"),
      BC_UI_CAPTURE:output, BC_UI_FILES:project, BC_UI_FILES_WIDTH:"640", BC_UI_TREE:mode, BC_UI_LANG:lang};
    if(mode==="commit") { env.BC_UI_FILE="example.rs"; env.BC_UI_FILES_WIDTH="360"; }
    if(lang==="pl") env.BC_UI_LIGHT="1";
    execFileSync(resolve(process.argv[2]),{env,stdio:"inherit",timeout:60000});
    if(mode==="commit" && require("node:fs").readFileSync(join(project,"changed.rs"),"utf8")!=="fn main() {}\n") throw Error("Unexpected save");
    if(!statSync(output).size) throw Error("Missing frame");
    if(process.argv[3]) copyFileSync(output,join(process.argv[3],mode+".png"));
  }
} finally {rmSync(root,{recursive:true,force:true,maxRetries:5});}
