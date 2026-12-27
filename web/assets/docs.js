const $=s=>document.querySelector(s)
const root=document.documentElement, ko=root.lang==='ko'
const menu=$('#menu'), sidebar=$('#side'), dialog=$('dialog'), input=$('input'), results=$('#results')
function navigation(open){
  menu.setAttribute('aria-expanded',String(open))
  sidebar.classList.toggle('open',open)
}
menu.onclick=()=>navigation(!sidebar.classList.contains('open'))
document.addEventListener('click',event=>{
  if(!menu.contains(event.target)&&!sidebar.contains(event.target)) navigation(false)
})
$('#theme').onclick=()=>{
  root.dataset.theme=root.dataset.theme==='dark'?'light':'dark'
  try{localStorage.setItem('okctx-ui',root.dataset.theme)}catch{}
}
function find(){
  results.replaceChildren()
  const terms=input.value.normalize('NFC').toLowerCase().trim().split(/\s+/)
  const ranked=entries.map(([title,url,body])=>{
    let score=0
    for(const term of terms){
      if(title.toLowerCase().includes(term))score+=5
      else if(body.toLowerCase().includes(term))score++
      else return null
    }
    return {title,url,body,score}
  }).filter(Boolean).sort((a,b)=>b.score-a.score)
  for(const item of ranked){
    if(results.children.length>=15)break
    if(!terms[0]&&item.url.includes('#'))continue
    const a=document.createElement('a'), small=document.createElement('small')
    a.href=item.url
    a.textContent=item.title
    small.textContent=item.body
    a.append(small)
    a.onclick=()=>dialog.close()
    results.append(a)
  }
  if(!results.children.length)results.textContent=ko?'일치하는 문서가 없습니다.':'No matching pages.'
}
$('#search').onclick=()=>{
  navigation(false);dialog.showModal();input.select();find()
}
dialog.onclick=e=>{if(e.target===dialog)dialog.close()}
input.oninput=find
document.addEventListener('keydown',e=>{
  if(e.isComposing)return
  if(e.key==='Escape')navigation(false)
  if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='k'||(!dialog.open&&e.key==='/')){
    e.preventDefault();$('#search').click()
  }
  if(!dialog.open)return
  const items=[input,...results.querySelectorAll('a')], i=items.indexOf(document.activeElement)
  if(e.key==='Enter'&&i===0){e.preventDefault();items[1]?.click()}
  if(e.key==='ArrowDown'||e.key==='ArrowUp'){
    e.preventDefault();items[(i+items.length+(e.key==='ArrowUp'?-1:1))%items.length].focus()
  }
})
for(const pre of document.querySelectorAll('pre')){
  const wrap=document.createElement('div'), button=document.createElement('button')
  wrap.className='block';pre.before(wrap);wrap.append(pre,button)
  button.className='copy';button.setAttribute('aria-label',ko?'코드 복사':'Copy code')
  button.textContent=ko?'복사':'Copy'
  button.onclick=async()=>{
    try{await navigator.clipboard.writeText(pre.innerText.trimEnd());button.textContent='✓'}
    catch{const range=document.createRange();range.selectNodeContents(pre);getSelection().removeAllRanges();getSelection().addRange(range);button.textContent='Ctrl C'}
    setTimeout(()=>button.textContent=ko?'복사':'Copy',1500)
  }
}
const sections=[...document.querySelectorAll('article h2')],links=document.querySelectorAll('aside>a')
function highlight(){
  const current=Math.max(0,sections.findLastIndex(h=>h.getBoundingClientRect().top<=135))
  links.forEach((a,i)=>a.classList.toggle('active',current===i))
}
document.addEventListener('scroll',highlight,{passive:true});highlight()
