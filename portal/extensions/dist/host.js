(()=>{var m=Object.freeze({prefix:"fluent",shadowRootMode:"open",registry:globalThis.customElements});var mn={darkRed:"dark-red",cranberry:"cranberry",red:"red",pumpkin:"pumpkin",peach:"peach",marigold:"marigold",gold:"gold",brass:"brass",brown:"brown",forest:"forest",seafoam:"seafoam",darkGreen:"dark-green",lightTeal:"light-teal",teal:"teal",steel:"steel",blue:"blue",royalBlue:"royal-blue",cornflower:"cornflower",navy:"navy",lavender:"lavender",purple:"purple",grape:"grape",lilac:"lilac",pink:"pink",magenta:"magenta",plum:"plum",beige:"beige",mink:"mink",platinum:"platinum",anchor:"anchor"},bn={neutral:"neutral",brand:"brand",colorful:"colorful",...mn};var pi=`${m.prefix}-avatar`;var wt=class{constructor(e,o,r=!1){this.evaluate=e,this.policy=o,this.isVolatile=r}};var te;(function(t){t[t.needsArrayObservation=1101]="needsArrayObservation",t[t.onlySetDOMPolicyOnce=1201]="onlySetDOMPolicyOnce",t[t.bindingInnerHTMLRequiresTrustedTypes=1202]="bindingInnerHTMLRequiresTrustedTypes",t[t.twoWayBindingRequiresObservables=1203]="twoWayBindingRequiresObservables",t[t.hostBindingWithoutHost=1204]="hostBindingWithoutHost",t[t.unsupportedBindingBehavior=1205]="unsupportedBindingBehavior",t[t.directCallToHTMLTagNotAllowed=1206]="directCallToHTMLTagNotAllowed",t[t.onlySetTemplatePolicyOnce=1207]="onlySetTemplatePolicyOnce",t[t.cannotSetTemplatePolicyAfterCompilation=1208]="cannotSetTemplatePolicyAfterCompilation",t[t.blockedByDOMPolicy=1209]="blockedByDOMPolicy",t[t.invalidHydrationAttributeMarker=1210]="invalidHydrationAttributeMarker",t[t.duplicateRenderInstruction=1211]="duplicateRenderInstruction",t[t.missingElementDefinition=1401]="missingElementDefinition",t[t.noRegistrationForContext=1501]="noRegistrationForContext",t[t.noFactoryForResolver=1502]="noFactoryForResolver",t[t.invalidResolverStrategy=1503]="invalidResolverStrategy",t[t.cannotAutoregisterDependency=1504]="cannotAutoregisterDependency",t[t.cannotResolveKey=1505]="cannotResolveKey",t[t.cannotConstructNativeFunction=1506]="cannotConstructNativeFunction",t[t.cannotJITRegisterNonConstructor=1507]="cannotJITRegisterNonConstructor",t[t.cannotJITRegisterIntrinsic=1508]="cannotJITRegisterIntrinsic",t[t.cannotJITRegisterInterface=1509]="cannotJITRegisterInterface",t[t.invalidResolver=1510]="invalidResolver",t[t.invalidKey=1511]="invalidKey",t[t.noDefaultResolver=1512]="noDefaultResolver",t[t.cyclicDependency=1513]="cyclicDependency",t[t.connectUpdateRequiresController=1514]="connectUpdateRequiresController"})(te||(te={}));var nt=t=>typeof t=="function",we=t=>typeof t=="string",hi=()=>{};var Jd=Object.create(null),le={warn(t,e){},error(t,e){return new Error(`Error ${t}`)},addMessages(t){Object.assign(Jd,t)}};var fi=Object.freeze([]);function Jt(){let t=new Map;return Object.freeze({register(e){return t.has(e.type)?!1:(t.set(e.type,e),!0)},getByType(e){return t.get(e)},getForInstance(e){if(e!=null)return t.get(e.constructor)}})}function Zo(){let t=new WeakMap;return function(e){let o=t.get(e);if(o===void 0){let r=Reflect.getPrototypeOf(e);for(;o===void 0&&r!==null;)o=t.get(r),r=Reflect.getPrototypeOf(r);o=o===void 0?[]:o.slice(0),t.set(e,o)}return o}}function ze(t){t.prototype.toJSON=hi}var er=class extends wt{createObserver(){return this}bind(e){return this.evaluate(e.source,e.context)}};ze(er);function tr(t,e){return new er(t,e)}var Qt=class{constructor(e,o){this.sub1=void 0,this.sub2=void 0,this.spillover=void 0,this.subject=e,this.sub1=o}has(e){return this.spillover===void 0?this.sub1===e||this.sub2===e:this.spillover.indexOf(e)!==-1}subscribe(e){let o=this.spillover;if(o===void 0){if(this.has(e))return;if(this.sub1===void 0){this.sub1=e;return}if(this.sub2===void 0){this.sub2=e;return}this.spillover=[this.sub1,this.sub2,e],this.sub1=void 0,this.sub2=void 0}else o.indexOf(e)===-1&&o.push(e)}unsubscribe(e){let o=this.spillover;if(o===void 0)this.sub1===e?this.sub1=void 0:this.sub2===e&&(this.sub2=void 0);else{let r=o.indexOf(e);r!==-1&&o.splice(r,1)}}notify(e){let o=this.spillover,r=this.subject;if(o===void 0){let n=this.sub1,i=this.sub2;n!==void 0&&n.handleChange(r,e),i!==void 0&&i.handleChange(r,e)}else for(let n=0,i=o.length;n<i;++n)o[n].handleChange(r,e)}},Zt=class{constructor(e){this.subscribers={},this.subjectSubscribers=null,this.subject=e}notify(e){var o,r;(o=this.subscribers[e])===null||o===void 0||o.notify(e),(r=this.subjectSubscribers)===null||r===void 0||r.notify(e)}subscribe(e,o){var r,n;let i;o?i=(r=this.subscribers[o])!==null&&r!==void 0?r:this.subscribers[o]=new Qt(this.subject):i=(n=this.subjectSubscribers)!==null&&n!==void 0?n:this.subjectSubscribers=new Qt(this.subject),i.subscribe(e)}unsubscribe(e,o){var r,n;o?(r=this.subscribers[o])===null||r===void 0||r.unsubscribe(e):(n=this.subjectSubscribers)===null||n===void 0||n.unsubscribe(e)}};var it=[],vn=[],Qd=globalThis.requestAnimationFrame,xn=!0;function Zd(){if(vn.length)throw vn.shift()}function eu(t){try{t.call()}catch(e){if(xn)vn.push(e),setTimeout(Zd,0);else throw it.length=0,e}}function yn(){let e=0;for(;e<it.length;)if(eu(it[e]),e++,e>1024){for(let o=0,r=it.length-e;o<r;o++)it[o]=it[o+e];it.length-=e,e=0}it.length=0}function gi(t){it.push(t),it.length<2&&(xn?Qd(yn):yn())}var L=Object.freeze({enqueue:gi,next:()=>new Promise(gi),process:yn,setMode:t=>xn=t});var Bt=Object.freeze({unknown:void 0,coupled:1}),w=(()=>{let t=L.enqueue,e=/(:|&&|\|\||if|\?\.)/,o=new WeakMap,r,n=d=>{throw le.error(te.needsArrayObservation)};function i(d){var c;let y=(c=d.$fastController)!==null&&c!==void 0?c:o.get(d);return y===void 0&&(Array.isArray(d)?y=n(d):o.set(d,y=new Zt(d))),y}let a=Zo();class s{constructor(c){this.name=c,this.field=`_${c}`,this.callback=`${c}Changed`}getValue(c){return r!==void 0&&r.watch(c,this.name),c[this.field]}setValue(c,y){let x=this.field,N=c[x];if(N!==y){c[x]=y;let g=c[this.callback];nt(g)&&g.call(c,N,y),i(c).notify(this.name)}}}class u extends Qt{constructor(c,y,x=!1){super(c,y),this.expression=c,this.isVolatileBinding=x,this.needsRefresh=!0,this.needsQueue=!0,this.isAsync=!0,this.first=this,this.last=null,this.propertySource=void 0,this.propertyName=void 0,this.notifier=void 0,this.next=void 0}setMode(c){this.isAsync=this.needsQueue=c}bind(c){let y=this.observe(c.source,c.context);return!c.isBound&&this.requiresUnbind(c)&&c.onUnbind(this),y}requiresUnbind(c){return c.sourceLifetime!==Bt.coupled||this.first!==this.last||this.first.propertySource!==c.source}unbind(c){this.dispose()}observe(c,y){this.needsRefresh&&this.last!==null&&this.dispose();let x=r;r=this.needsRefresh?this:void 0,this.needsRefresh=this.isVolatileBinding;let N;try{N=this.expression(c,y)}finally{r=x}return N}disconnect(){this.dispose()}dispose(){if(this.last!==null){let c=this.first;for(;c!==void 0;)c.notifier.unsubscribe(this,c.propertyName),c=c.next;this.last=null,this.needsRefresh=this.needsQueue=this.isAsync}}watch(c,y){let x=this.last,N=i(c),g=x===null?this.first:{};if(g.propertySource=c,g.propertyName=y,g.notifier=N,N.subscribe(this,y),x!==null){if(!this.needsRefresh){let k;r=void 0,k=x.propertySource[x.propertyName],r=this,c===k&&(this.needsRefresh=!0)}x.next=g}this.last=g}handleChange(){this.needsQueue?(this.needsQueue=!1,t(this)):this.isAsync||this.call()}call(){this.last!==null&&(this.needsQueue=this.isAsync,this.notify(this))}*records(){let c=this.first;for(;c!==void 0;)yield c,c=c.next}}return ze(u),Object.freeze({setArrayObserverFactory(d){n=d},getNotifier:i,track(d,c){r&&r.watch(d,c)},trackVolatile(){r&&(r.needsRefresh=!0)},notify(d,c){i(d).notify(c)},defineProperty(d,c){we(c)&&(c=new s(c)),a(d).push(c),Reflect.defineProperty(d,c.name,{enumerable:!0,get(){return c.getValue(this)},set(y){c.setValue(this,y)}})},getAccessors:a,binding(d,c,y=this.isVolatileBinding(d)){return new u(d,c,y)},isVolatileBinding(d){return e.test(d.toString())}})})();function B(t,e){w.defineProperty(t,e)}var mi=(()=>{let t=null;return{get(){return t},set(e){t=e}}})(),pt=Object.freeze({default:{index:0,length:0,get event(){return pt.getEvent()},eventDetail(){return this.event.detail},eventTarget(){return this.event.target}},getEvent(){return mi.get()},setEvent(t){mi.set(t)}});var kn=class extends wt{createObserver(e){return w.binding(this.evaluate,e,this.isVolatile)}};function or(t,e,o=w.isVolatileBinding(t)){return new kn(t,e,o)}var V=Object.freeze({none:0,attribute:1,booleanAttribute:2,property:3,content:4,tokenList:5,event:6});var tu=/^[\u0000-\u0020\u007F]+|[\u0000-\u0020\u007F]+$/g,ou=/[\u0000-\u0020\u007F]+/g,ru=/^(?:javascript|vbscript|data):/;function Sn(t){return t.replace(tu,"")}function nu(t){try{return decodeURIComponent(t)}catch{return t}}function iu(t){let e=Sn(t);for(let o=0;o<3;++o){let r=nu(e);if(r===e)break;e=Sn(r)}return e=e.replace(ou,"").toLowerCase(),ru.test(e)}function au(t){let e=Sn(t);return iu(e)?"":e}function ht(t,e,o,r){return(n,i,a,...s)=>{a!=null&&(a=au(`${a}`)),r(n,i,a,...s)}}function f(t,e,o,r){throw le.error(te.blockedByDOMPolicy,{aspectName:o,tagName:t??"text"})}var su={"a.href":ht,"area.href":ht,"embed.src":f,"form.action":ht,"frame.src":ht,"iframe.src":ht,"iframe.srcdoc":f,"link.href":f,"object.data":f,"script.src":f,"script.text":f},lu={"button.formaction":ht,"input.formaction":ht,"object.codebase":f},cu={"button.formAction":ht,"input.formAction":ht,"object.codeBase":f,"script.innerText":f,"script.textContent":f,"style.innerText":f,"style.textContent":f};function du(t,e,o){var r;let n=e===V.attribute?lu:e===V.property?cu:void 0;if(n){let i=`${t}.${o}`;return(r=n[i])!==null&&r!==void 0?r:su[i]}}var uu={onabort:f,onauxclick:f,onbeforeinput:f,onbeforematch:f,onblur:f,oncancel:f,oncanplay:f,oncanplaythrough:f,onchange:f,onclick:f,onclose:f,oncontextlost:f,oncontextmenu:f,oncontextrestored:f,oncopy:f,oncuechange:f,oncut:f,ondblclick:f,ondrag:f,ondragend:f,ondragenter:f,ondragleave:f,ondragover:f,ondragstart:f,ondrop:f,ondurationchange:f,onemptied:f,onended:f,onerror:f,onfocus:f,onformdata:f,oninput:f,oninvalid:f,onkeydown:f,onkeypress:f,onkeyup:f,onload:f,onloadeddata:f,onloadedmetadata:f,onloadstart:f,onmousedown:f,onmouseenter:f,onmouseleave:f,onmousemove:f,onmouseout:f,onmouseover:f,onmouseup:f,onpaste:f,onpause:f,onplay:f,onplaying:f,onprogress:f,onratechange:f,onreset:f,onresize:f,onscroll:f,onsecuritypolicyviolation:f,onseeked:f,onseeking:f,onselect:f,onslotchange:f,onstalled:f,onsubmit:f,onsuspend:f,ontimeupdate:f,ontoggle:f,onvolumechange:f,onwaiting:f,onwebkitanimationend:f,onwebkitanimationiteration:f,onwebkitanimationstart:f,onwebkittransitionend:f,onwheel:f};function pu(t,e){if(t===V.property&&e==="innerHTML")return f;if(t===V.attribute||t===V.property||t===V.event)return uu[e]}function bi(t,e,o,r){var n;let i=(n=du((t??"").toLowerCase(),e,o))!==null&&n!==void 0?n:pu(e,o);return i?i(t,e,o,r):r}var vi=t=>t,hu=globalThis.trustedTypes?globalThis.trustedTypes.createPolicy("fast-html",{createHTML:vi}):{createHTML:vi},yi=Object.freeze({createHTML(t){return hu.createHTML(t)},protect:bi}),$n=yi,ft=Object.freeze({get policy(){return $n},setPolicy(t){if($n!==yi)throw le.error(te.onlySetDOMPolicyOnce);$n=t},setAttribute(t,e,o){o==null?t.removeAttribute(e):t.setAttribute(e,o)},setBooleanAttribute(t,e,o){o?t.setAttribute(e,""):t.removeAttribute(e)}});var wn="boolean",xi="reflect",eo=Object.freeze({locate:Zo()}),Si={toView(t){return t?"":null},fromView(t){return!!t}};function ki(t){if(t==null)return null;let e=t*1;return isNaN(e)?null:e}var Be={toView(t){let e=ki(t);return e&&e.toString()},fromView:ki},$o=class t{constructor(e,o,r=o.toLowerCase(),n=xi,i){this.guards=new Set,this.Owner=e,this.name=o,this.attribute=r,this.mode=n,this.converter=i,this.fieldName=`_${o}`,this.callbackName=`${o}Changed`,this.hasCallback=this.callbackName in e.prototype,n===wn&&i===void 0&&(this.converter=Si)}setValue(e,o){let r=e[this.fieldName],n=this.converter;n!==void 0&&(o=n.fromView(o)),r!==o&&(e[this.fieldName]=o,this.tryReflectToAttribute(e),this.hasCallback&&e[this.callbackName](r,o),e.$fastController.notify(this.name))}getValue(e){return w.track(e,this.name),e[this.fieldName]}onAttributeChangedCallback(e,o){this.guards.has(e)||(this.guards.add(e),this.mode===wn?this.setValue(e,o!==null):this.setValue(e,o),this.guards.delete(e))}tryReflectToAttribute(e){let o=this.mode,r=this.guards;r.has(e)||o==="fromView"||L.enqueue(()=>{r.add(e);let n=e[this.fieldName];switch(o){case xi:{let i=this.converter;ft.setAttribute(e,this.attribute,i!==void 0?i.toView(n):n);break}case wn:ft.setBooleanAttribute(e,this.attribute,n);break}r.delete(e)})}static collect(e,...o){let r=[];o.push(eo.locate(e));for(let n=0,i=o.length;n<i;++n){let a=o[n];if(a!==void 0)for(let s=0,u=a.length;s<u;++s){let d=a[s];we(d)?r.push(new t(e,d)):r.push(new t(e,d.property,d.attribute,d.mode,d.converter))}}return r}};function p(t,e){let o;function r(n,i){arguments.length>1&&(o.property=i),eo.locate(n.constructor).push(o)}if(arguments.length>1){o={},r(t,e);return}return o=t===void 0?{}:t,r}var Bn;function $i(t){return t.reduce((e,o)=>(o instanceof Ee?e.push(...$i(o.styles)):e.push(o),e),[])}var Ee=class t{get strategy(){return this._strategy===null&&(Bn||t.setDefaultStrategy(t.supportsAdoptedStyleSheets?fu():mu()),this.withStrategy(Bn)),this._strategy}constructor(e){this.styles=e,this.targets=new WeakSet,this._strategy=null}addStylesTo(e){this.strategy.addStylesTo(e),this.targets.add(e)}removeStylesFrom(e){this.strategy.removeStylesFrom(e),this.targets.delete(e)}isAttachedTo(e){return this.targets.has(e)}withStrategy(e){return this._strategy=new e($i(this.styles)),this}static setDefaultStrategy(e){Bn=e}static normalize(e){return e===void 0?void 0:Array.isArray(e)?new t(e):e instanceof t?e:new t([e])}};Ee.supportsAdoptedStyleSheets=Array.isArray(document.adoptedStyleSheets)&&"replace"in CSSStyleSheet.prototype;function fu(){let t=new Map;return class{constructor(o){this.sheets=o.map(r=>{if(r instanceof CSSStyleSheet)return r;let n=t.get(r);return n===void 0&&(n=new CSSStyleSheet,n.replaceSync(r),t.set(r,n)),n})}addStylesTo(o){let r=o;r.adoptedStyleSheets=[...r.adoptedStyleSheets,...this.sheets]}removeStylesFrom(o){let r=o;r.adoptedStyleSheets=r.adoptedStyleSheets.filter(n=>this.sheets.indexOf(n)===-1)}}}var gu=0;function mu(){return class{constructor(e){this.styles=e,this.styleClass=`fast-${++gu}`}addStylesTo(e){let o=e===document?document.body:e;for(let r=0;r<this.styles.length;r++){let n=document.createElement("style");n.innerHTML=this.styles[r],n.className=this.styleClass,o.append(n)}}removeStylesFrom(e){let o=e===document?document.body:e,r=o.querySelectorAll(`.${this.styleClass}`);for(let n=0,i=r.length;n<i;++n)o.removeChild(r[n])}}}var Pn={define(t,e,o,r,n){r.define(t,e,o)}};var bu={},wi=new WeakMap,Nn=Jt(),rr=new WeakMap,Bi=new WeakMap,to=Object.freeze({register(t){if(!Nn.register(t))return!1;let e=Ni(t.registry);return Object.prototype.hasOwnProperty.call(e,t.name)||w.defineProperty(e,t.name),e[t.name]=t.type,!0},getByType:Nn.getByType,getForInstance:Nn.getForInstance,whenRegistered:vu});function Ni(t=customElements){if(t===customElements)return bu;let e=wi.get(t);return e||(e={},wi.set(t,e)),e}function Pi(t){return t===void 0?void 0:to.getByType(t)}function vu(t,e=customElements){let o=Ni(e);Object.prototype.hasOwnProperty.call(o,t)||w.defineProperty(o,t);let r=Pi(o[t]);return r!==void 0?Promise.resolve(r):new Promise(n=>{let i=w.getNotifier(o),a={handleChange:()=>{let s=Pi(o[t]);s!==void 0&&(i.unsubscribe(a,t),n(s))}};i.subscribe(a,t)})}function Fi(t,e){if(Bi.has(e))return!1;let o=rr.get(t),r=o===void 0;o===void 0&&(o=new Set,rr.set(t,o));let n=new WeakRef(e);return o.add(n),Bi.set(e,n),r}function Ci(t,e){let o=rr.get(t);if(o!==void 0){rr.delete(t);for(let r of o){let n=r.deref();n!==void 0&&e(n)}}}var Ai={mode:"open"},Ti={},Ii=new Set,ir=new WeakMap,nr=new WeakMap,Mt=new WeakMap,zi=new WeakMap,yu=new WeakMap;function xu(t){return nt(t)}function ku(t){return typeof t?.then=="function"}function Ei(t,e){if(nr.delete(t),t.template===void 0&&e!==void 0&&(t.template=e),t.template!==void 0)return Mt.delete(t),ir.delete(t),t.template}function Fn(t,e=t.registry,o){if(!o?.length)return;let r=t,n=zi.get(r);if(!n?.has(e)){n===void 0&&(n=new WeakSet,zi.set(r,n)),n.add(e);for(let i of o)i(t)}}function ar(t){var e;return(e=yu.get(t))!==null&&e!==void 0?e:null}function Cn(t){if(t.template!==void 0)return Mt.delete(t),t.template;let e=nr.get(t);if(e)return e;let o=ir.get(t);if(!o)return;Mt.delete(t);let r;try{r=o(t)}catch(n){throw Mt.set(t,n),n}if(ku(r)){let n=Promise.resolve(r).then(i=>Ei(t,i)).catch(i=>{throw nr.delete(t),Mt.set(t,i),i});return nr.set(t,n),n}return Ei(t,r)}function Su(t,e){let o=t;if(e===void 0){Mt.delete(o);return}Mt.set(o,e)}var Xe=class t{get isDefined(){return this.platformDefined}constructor(e,o=e.definition){var r;this.platformDefined=!1,we(o)&&(o={name:o}),this.type=e,this.name=o.name,this.registry=(r=o.registry)!==null&&r!==void 0?r:customElements,xu(o.template)?ir.set(this,o.template):this.template=o.template;let n=e.prototype,i=$o.collect(e,o.attributes),a=new Array(i.length),s={},u={};for(let d=0,c=i.length;d<c;++d){let y=i[d];a[d]=y.attribute,s[y.name]=y,u[y.attribute]=y,w.defineProperty(n,y)}Reflect.defineProperty(e,"observedAttributes",{value:a,enumerable:!0}),this.attributes=i,this.propertyLookup=s,this.attributeLookup=u,this.shadowOptions=o.shadowOptions===void 0?Ai:o.shadowOptions===null?void 0:Object.assign(Object.assign({},Ai),o.shadowOptions),this.elementOptions=o.elementOptions===void 0?Ti:Object.assign(Object.assign({},Ti),o.elementOptions),this.styles=Ee.normalize(o.styles),this.schema=o.schema,to.register(this)}define(e=this.registry,o){let r=this.type;if(!e.get(this.name)){if(Fn(this,e,o),this.template===void 0&&ir.has(this))return Promise.resolve().then(()=>Cn(this)).then(i=>{if(i!==void 0&&!e.get(this.name)){let a=this.platformDefined;this.platformDefined=!0,Pn.define(this.name,r,this.elementOptions,e,a)}}).catch(i=>{Su(this,i),w.notify(this,"template")}),this;let n=this.platformDefined;this.platformDefined=!0,Pn.define(this.name,r,this.elementOptions,e,n)}return this}static compose(e,o){let r=Ii.has(e)||to.getByType(e)?new t(class extends e{},o):new t(e,o);return Promise.resolve(r)}static registerBaseType(e){Ii.add(e)}};Xe.getByType=to.getByType;Xe.getForInstance=to.getForInstance;w.defineProperty(Xe.prototype,"template");var $u={bubbles:!0,composed:!0,cancelable:!0},An="isConnected",Di=new WeakMap,Tn=Symbol("fast-late-attribute-observer");function sr(t){var e,o;return(o=(e=t.shadowRoot)!==null&&e!==void 0?e:Di.get(t))!==null&&o!==void 0?o:null}var Oi,Oe;(function(t){t[t.connecting=0]="connecting",t[t.connected=1]="connected",t[t.disconnecting=2]="disconnecting",t[t.disconnected=3]="disconnected"})(Oe||(Oe={}));var Pt=class t{get isConnected(){return w.track(this,An),this.stage===Oe.connected}get context(){var e,o;return(o=(e=this.view)===null||e===void 0?void 0:e.context)!==null&&o!==void 0?o:pt.default}get isBound(){var e,o;return(o=(e=this.view)===null||e===void 0?void 0:e.isBound)!==null&&o!==void 0?o:!1}get sourceLifetime(){var e;return(e=this.view)===null||e===void 0?void 0:e.sourceLifetime}get template(){var e;if(this._template===null){let o=this.definition;this.source.resolveTemplate?this._template=this.source.resolveTemplate():o.template&&(this._template=(e=o.template)!==null&&e!==void 0?e:null)}return this._template}set template(e){this._template!==e&&(this._template=e,this.needsInitialization||this.renderTemplate(e))}get shadowOptions(){return this._shadowRootOptions}set shadowOptions(e){if(this._shadowRootOptions===void 0&&e!==void 0){this._shadowRootOptions=e;let o=this.source.shadowRoot;o?this.hasExistingShadowRoot=!0:(o=this.source.attachShadow(e),e.mode==="closed"&&Di.set(this.source,o))}}get mainStyles(){var e;if(this._mainStyles===null){let o=this.definition;this.source.resolveStyles?this._mainStyles=this.source.resolveStyles():o.styles&&(this._mainStyles=(e=o.styles)!==null&&e!==void 0?e:null)}return this._mainStyles}set mainStyles(e){this._mainStyles!==e&&(this._mainStyles!==null&&this.removeStyles(this._mainStyles),this._mainStyles=e,this.needsInitialization||this.addStyles(e))}constructor(e,o){this.boundObservables=null,this.needsInitialization=!0,this.hasExistingShadowRoot=!1,this.isPrerendered=new Promise(i=>{this._resolvePrerendered=i}),this.isHydrated=new Promise(i=>{this._resolveHydrated=i}),this._template=null,this.stage=Oe.disconnected,this.guardBehaviorConnection=!1,this.behaviors=null,this.behaviorsConnected=!1,this._mainStyles=null,this.$fastController=this,this.view=null,this._notifier=new Zt(e),this.source=e,this.definition=o,this.shadowOptions=o.shadowOptions;let r=Reflect.getPrototypeOf(e),n=r===null?[]:w.getAccessors(r);if(n.length>0){let i=this.boundObservables=Object.create(null);for(let a=0,s=n.length;a<s;++a){let u=n[a].name,d=e[u];d!==void 0&&(delete e[u],i[u]=d)}Object.keys(i).length===0&&(this.boundObservables=null)}this.captureBoundObservables()}get subject(){return this._notifier.subject}notify(e){this._notifier.notify(e)}subscribe(e,o){this._notifier.subscribe(e,o)}unsubscribe(e,o){this._notifier.unsubscribe(e,o)}onUnbind(e){var o;(o=this.view)===null||o===void 0||o.onUnbind(e)}addBehavior(e){var o,r;let n=(o=this.behaviors)!==null&&o!==void 0?o:this.behaviors=new Map,i=(r=n.get(e))!==null&&r!==void 0?r:0;i===0?(n.set(e,1),e.addedCallback&&e.addedCallback(this),e.connectedCallback&&!this.guardBehaviorConnection&&(this.stage===Oe.connected||this.stage===Oe.connecting)&&e.connectedCallback(this)):n.set(e,i+1)}removeBehavior(e,o=!1){let r=this.behaviors;if(r===null)return;let n=r.get(e);n!==void 0&&(n===1||o?(r.delete(e),e.disconnectedCallback&&this.stage!==Oe.disconnected&&e.disconnectedCallback(this),e.removedCallback&&e.removedCallback(this)):r.set(e,n-1))}addStyles(e){var o;if(!e)return;let r=this.source;e instanceof HTMLElement?((o=sr(r))!==null&&o!==void 0?o:this.source).append(e):e.isAttachedTo(r)||e.addStylesTo(r)}removeStyles(e){var o;if(!e)return;let r=this.source;e instanceof HTMLElement?((o=sr(r))!==null&&o!==void 0?o:r).removeChild(e):e.isAttachedTo(r)&&e.removeStylesFrom(r)}connect(){this.stage===Oe.disconnected&&(this.stage=Oe.connecting,this.captureBoundObservables(),this.syncLateAttributes(),this.observeLateAttributes(),this.bindObservables(),this.connectBehaviors(),this.needsInitialization?(this.renderTemplate(this.template),this.addStyles(this.mainStyles),this.needsInitialization=!1):this.view!==null&&this.view.bind(this.source),this.stage=Oe.connected,w.notify(this,An))}bindObservables(){if(this.boundObservables!==null){let e=this.source,o=this.boundObservables,r=Object.keys(o);for(let n=0,i=r.length;n<i;++n){let a=r[n];e[a]=o[a]}this.boundObservables=null}}captureBoundObservables(){let e=this.source,o=Object.getOwnPropertyNames(e),r=i=>{let a=Reflect.getPrototypeOf(e);for(;a!==null;){let s=Reflect.getOwnPropertyDescriptor(a,i);if(s?.get||s?.set)return!0;a=Reflect.getPrototypeOf(a)}return!1},n=this.boundObservables;for(let i=0,a=o.length;i<a;++i){let u=o[i];if(!r(u))continue;let d=e[u];if(d===void 0){delete e[u];continue}delete e[u],(n??(n=this.boundObservables=Object.create(null)))[u]=d}}syncLateAttributes(){let e=ar(this.definition);if(e!==null)for(let o of Object.keys(e))this.source.hasAttribute(o)&&this.onAttributeChangedCallback(o,null,this.source.getAttribute(o))}observeLateAttributes(){let e=ar(this.definition);if(e===null)return;let o=this.source;o[Tn]===void 0&&(o[Tn]=new MutationObserver(r=>{let n=o.$fastController,i=ar(n.definition);if(i!==null)for(let a=0,s=r.length;a<s;++a){let u=r[a].attributeName;u===null||i[u]===void 0||n.onAttributeChangedCallback(u,null,o.getAttribute(u))}}),o[Tn].observe(o,{attributes:!0,attributeFilter:Object.keys(e)}))}connectBehaviors(){if(this.behaviorsConnected===!1){let e=this.behaviors;if(e!==null){this.guardBehaviorConnection=!0;for(let o of e.keys())o.connectedCallback&&o.connectedCallback(this);this.guardBehaviorConnection=!1}this.behaviorsConnected=!0}}disconnectBehaviors(){if(this.behaviorsConnected===!0){let e=this.behaviors;if(e!==null)for(let o of e.keys())o.disconnectedCallback&&o.disconnectedCallback(this);this.behaviorsConnected=!1}}disconnect(){this.stage===Oe.connected&&(this.stage=Oe.disconnecting,w.notify(this,An),this.view!==null&&this.view.unbind(),this.disconnectBehaviors(),this.stage=Oe.disconnected)}onAttributeChangedCallback(e,o,r){let n=this.definition.attributeLookup[e];n!==void 0&&n.onAttributeChangedCallback(this.source,r)}emit(e,o,r){return this.stage===Oe.connected?this.source.dispatchEvent(new CustomEvent(e,Object.assign(Object.assign({detail:o},$u),r))):!1}renderTemplate(e){var o;let r=this.source,n=(o=sr(r))!==null&&o!==void 0?o:r;if(this.view!==null)this.view.dispose(),this.view=null;else if((!this.needsInitialization||this.hasExistingShadowRoot)&&(!this.hasExistingShadowRoot||!this.needsInitialization))for(let i=n.firstChild;i!==null;i=n.firstChild)n.removeChild(i);if(e){let i=this.hasExistingShadowRoot&&this.needsInitialization,a=!1;i&&t.hydrationHook&&(a=t.hydrationHook(this,e,r,n)),a||this.renderClientSide(e,r,n),this._resolvePrerendered(i),this._resolveHydrated(a)}else this.needsInitialization&&(this._resolvePrerendered(!1),this._resolveHydrated(!1))}renderClientSide(e,o,r){if(this.hasExistingShadowRoot){for(let n=r.firstChild;n!==null;n=r.firstChild)r.removeChild(n);this.hasExistingShadowRoot=!1}this.view=e.render(o,r,o),this.view.sourceLifetime=Bt.coupled}static forCustomElement(e,o=!1){let r=e.$fastController;if(r!==void 0&&!o)return r;let n=Xe.getForInstance(e);if(n===void 0)throw le.error(te.missingElementDefinition);if(n.template===void 0&&Fi(n,e)){let i=w.getNotifier(n),a={handleChange:()=>{i.unsubscribe(a,"template"),Ci(n,s=>{let u=s;t.forCustomElement(u,!0),u.isConnected&&u.$fastController.connect()})}};i.subscribe(a,"template")}return e.$fastController=new Oi(e,n)}static setStrategy(e){Oi=e}static installHydrationHook(e){t.hydrationHook=e}};Pt.hydrationHook=null;ze(Pt);Pt.setStrategy(Pt);function lr(t){var e;return"adoptedStyleSheets"in t?t:(e=sr(t))!==null&&e!==void 0?e:t.getRootNode()}var cr=class t{constructor(e){let o=t.styleSheetCache;this.sheets=e.map(r=>{if(r instanceof CSSStyleSheet)return r;let n=o.get(r);return n===void 0&&(n=new CSSStyleSheet,n.replaceSync(r),o.set(r,n)),n})}addStylesTo(e){Mi(lr(e),this.sheets)}removeStylesFrom(e){Ri(lr(e),this.sheets)}};cr.styleSheetCache=new Map;var wu=0,Bu=()=>`fast-${++wu}`;function Hi(t){return t===document?document.body:t}var In=class{constructor(e){this.styles=e,this.styleClass=Bu()}addStylesTo(e){e=Hi(lr(e));let o=this.styles,r=this.styleClass;for(let n=0;n<o.length;n++){let i=document.createElement("style");i.innerHTML=o[n],i.className=r,e.append(i)}}removeStylesFrom(e){e=Hi(lr(e));let o=e.querySelectorAll(`.${this.styleClass}`);for(let r=0,n=o.length;r<n;++r)e.removeChild(o[r])}},Mi=(t,e)=>{t.adoptedStyleSheets=[...t.adoptedStyleSheets,...e]},Ri=(t,e)=>{t.adoptedStyleSheets=t.adoptedStyleSheets.filter(o=>e.indexOf(o)===-1)};if(Ee.supportsAdoptedStyleSheets){try{document.adoptedStyleSheets.push(),document.adoptedStyleSheets.splice(),Mi=(t,e)=>{t.adoptedStyleSheets.push(...e)},Ri=(t,e)=>{for(let o of e){let r=t.adoptedStyleSheets.indexOf(o);r!==-1&&t.adoptedStyleSheets.splice(r,1)}}}catch{}Ee.setDefaultStrategy(cr)}else Ee.setDefaultStrategy(In);function Li(t){let e=class extends t{constructor(){super(),Pt.forCustomElement(this)}$emit(o,r,n){return this.$fastController.emit(o,r,n)}connectedCallback(){this.$fastController.connect()}disconnectedCallback(){this.$fastController.disconnect()}attributeChangedCallback(o,r,n){this.$fastController.onAttributeChangedCallback(o,r,n)}};return Xe.registerBaseType(e),e}function Pu(t){return typeof t?.then=="function"}function Nu(t,e,o){return Array.isArray(e)&&(o=e,e=void 0),(nt(t)?Xe.compose(t,e):Xe.compose(this,t)).then(n=>{Fn(n,n.registry,o);let i=Cn(n);return Pu(i)?i.then(()=>n.define().type):n.define().type})}function Fu(t){return Li(t)}var C=Object.assign(Li(HTMLElement),{from:Fu,define:Nu});function je(t,e,o){return Object.assign({},o,{get(){return w.trackVolatile(),o.get.apply(this)}})}var zn=Jt(),En=Object.freeze({getForInstance:zn.getForInstance,getByType:zn.getByType,define(t){return zn.register({type:t}),t}});function _i(t,e){let o=[],r="";for(let n=0,i=t.length-1;n<i;++n){r+=t[n];let a=e[n];En.getForInstance(a)!==void 0&&(a=a.createCSS()),a instanceof Ee||a instanceof CSSStyleSheet?(r.trim()!==""&&(o.push(r),r=""),o.push(a)):r+=a}return r+=t[t.length-1],r.trim()!==""&&o.push(r),o}var v=((t,...e)=>new Ee(_i(t,e))),dr=class{constructor(e){this.value=e.length===0?"":e.length===1?e[0]:new Ee(e)}createCSS(){return this.value}};En.define(dr);v.partial=(t,...e)=>new dr(_i(t,e));var On=`fast-${Math.random().toString(36).substring(2,8)}`,ur=`${On}{`,wo=`}${On}`,Cu=wo.length,Au=0,Bo=()=>`${On}-${++Au}`,pr=Object.freeze({interpolation:t=>`${ur}${t}${wo}`,attribute:t=>`${Bo()}="${ur}${t}${wo}"`,comment:t=>`<!--${ur}${t}${wo}-->`}),Po=Object.freeze({parse(t,e){let o=t.split(ur);if(o.length===1)return null;let r=[];for(let n=0,i=o.length;n<i;++n){let a=o[n],s=a.indexOf(wo),u;if(s===-1)u=a;else{let d=a.substring(0,s);r.push(e[d]),u=a.substring(s+Cu)}u!==""&&r.push(u)}return r}});var Hn=Jt(),Pe=Object.freeze({getForInstance:Hn.getForInstance,getByType:Hn.getByType,define(t,e){return e=e||{},e.type=t,Hn.register(e),t},assignAspect(t,e){if(!e){t.aspectType=V.content;return}switch(t.sourceAspect=e,e[0]){case":":t.targetAspect=e.substring(1),t.aspectType=t.targetAspect==="classList"?V.tokenList:V.property;break;case"?":t.targetAspect=e.substring(1),t.aspectType=V.booleanAttribute;break;case"@":t.targetAspect=e.substring(1),t.aspectType=V.event;break;default:t.targetAspect=e,t.aspectType=V.attribute;break}}});var Rt=class{constructor(e){this.options=e}createHTML(e){return pr.attribute(e(this))}createBehavior(){return this}};ze(Rt);var Tu=t=>t.nodeType===1,Fo=t=>t?e=>e.nodeType===1&&e.matches(t):Tu,No=class extends Rt{get id(){return this._id}set id(e){this._id=e,this._controllerProperty=`${e}-c`}bind(e){let o=e.targets[this.targetNodeId];o[this._controllerProperty]=e,this.updateTarget(e.source,this.computeNodes(o)),this.observe(o),e.onUnbind(this)}unbind(e){let o=e.targets[this.targetNodeId];this.updateTarget(e.source,fi),this.disconnect(o),o[this._controllerProperty]=null}getSource(e){return e[this._controllerProperty].source}updateTarget(e,o){e[this.options.property]=o}computeNodes(e){let o=this.getNodes(e);return"filter"in this.options&&(o=o.filter(this.options.filter)),o}};var Iu=Symbol(),Wi=new WeakMap;function zu(t){let e=Object.freeze(Object.assign(Object.assign({},t),{[Iu]:!0}));return Wi.set(e,e),e}function Vi(t){return t.nodeType===Node.COMMENT_NODE}function ji(t){let e=t.getAttribute("data-fe");if(e===null)return null;let o=e.trim();if(!/^\d+$/.test(o))throw le.error(te.invalidHydrationAttributeMarker,{value:e});let r=parseInt(o,10);if(r<1)throw le.error(te.invalidHydrationAttributeMarker,{value:e});return r}var oo=zu({attributeMarkerName:"data-fe",contentBindingStartMarker(){return"fe:b"},contentBindingEndMarker(){return"fe:/b"},repeatStartMarker(){return"fe:r"},repeatEndMarker(){return"fe:/r"},elementBoundaryStartMarker(){return"fe:e"},elementBoundaryEndMarker(){return"fe:/e"},parseAttributeBindingCount:ji,resolveAttributeBindings(t,e,o){let r=ji(t);return r!==null?{factoryIndices:Array.from({length:r},(i,a)=>e+a),nextFactoryPointer:e+r,cleanup:()=>t.removeAttribute("data-fe")}:null},resolveContentBinding(t,e,o){return t==="fe:b"?{factoryIndices:[e],nextFactoryPointer:e+1}:null},isContentBindingStartMarker(t){return t==="fe:b"},isContentBindingEndMarker(t){return t==="fe:/b"},isRepeatViewStartMarker(t){return t==="fe:r"},isRepeatViewEndMarker(t){return t==="fe:/r"},isElementBoundaryStartMarker(t){return Vi(t)&&t.data==="fe:e"},isElementBoundaryEndMarker(t){return Vi(t)&&t.data==="fe:/e"}}),Eu=Wi.get(oo);function qi(){return Eu}var Co=Symbol.for("fe-hydration");function hr(t){return t[Co]===Co}var Ui="unknown",Gi="content following `<!--fe:b-->` content binding marker",Xi="matching `<!--fe:/b-->` content binding close marker",Yi="matching `<!--fe:/e-->` element boundary close marker";function Ki(t,e){let o=e?`: ${e}`:"";return`Hydration mismatch in <${t}>${o}. Install hydrationDebugger() from "@microsoft/fast-element/hydration.js" and pass it as enableHydration({ debugger: hydrationDebugger() }) for an "Expected / Received" report including the SSR HTML snippet.`}function Dn(t){return`no more attribute bindings (template defines ${t})`}function Ji(t){return`no more content bindings (template defines ${t})`}function Qi(t,e){let o=(t??Ui).toLowerCase();return Ki(o,e)}var Ou={formatBindingMismatch(t,e,o,r){return{message:Qi(r,void 0)}},formatStructuralError(t,e,o){return{message:Qi(e,o)}}},Hu=Ou;function fr(){return Hu}function gr(t){var e;return t?(e=t.getRootNode().host)===null||e===void 0?void 0:e.nodeName:void 0}var Mn,Rn,zf=(Mn=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(customElements),"define"))===null||Mn===void 0?void 0:Mn.value,Ef=(Rn=Object.getOwnPropertyDescriptor(Array.prototype,Symbol.iterator))===null||Rn===void 0?void 0:Rn.value,Du=new WeakMap;function Zi(t){return Du.get(Object.getPrototypeOf(t))===!0}function mr(t){return t.nodeType===8}function Mu(t){return t.nodeType===3}function ta(t){return mr(t)||Mu(t)?t.data.length:t.childNodes.length}var oa=133;function Ln(t,e){let o=document.createRange();return o.setStart(t,0),o.setEnd(e,ta(e)),o}function ea(t,e,o=t){let r=Ln(t,e),n=r.startContainer===t?document.createTreeWalker(r.commonAncestorContainer,oa):null,i=e.contains(o),a=!1;n!==null&&(n.currentNode=o);function s(u){if(n===null||!a&&u&&n.currentNode.contains(e))return null;let d=n.currentNode,c=u?n.nextSibling():n.nextNode();return a||!i||e.contains(c)?(c===e&&(i=!0),c):(n.currentNode=d,null)}return[s,()=>{if(n!==null&&!a&&(r.startContainer!==t||r.endContainer!==e||r.endOffset!==ta(e)||n.currentNode!==t&&n.currentNode!==e&&!r.intersectsNode(n.currentNode))){let u=n.currentNode;n=document.createTreeWalker(n.root,n.whatToShow,{acceptNode:d=>r.comparePoint(d,0)===0?NodeFilter.FILTER_ACCEPT:NodeFilter.FILTER_REJECT}),n.currentNode=u,a=!0}}]}function ra(t,e){let o=t.parentNode;if(o===null||o!==e.parentNode||t!==e&&!(t.compareDocumentPosition(e)&Node.DOCUMENT_POSITION_FOLLOWING)){let[a,s]=ea(t,e);return[a,s,()=>{}]}let r=t,n=null;function i(a=!1){if(n!==null)return n[0](a);if(a&&r===e)return null;let s=r;do if(a){if(s===e)return null;s=s.nextSibling}else{let u=s;for(s=s.firstChild;s===null;){if(u===e)return null;if(s=u.nextSibling,u=u.parentNode,u===o||u===null)break}}while(s!==null&&!(oa&1<<s.nodeType-1));return s!==null&&(r=s),s}return[i,()=>n?.[1](),()=>{n??(n=ea(t,e,r))}]}var Ao=class extends Error{constructor(e,o,r,n,i){super(e),this.factories=o,this.node=r,this.expected=n,this.received=i}},na=Element.prototype.removeAttribute,ia=Element.prototype.getAttribute,Ru=Element.prototype.hasAttribute;function sa(t,e,o){let r=t;for(;r!==null;){let n=Object.getOwnPropertyDescriptor(r,e);if(n!==void 0)return n.value===o;r=Object.getPrototypeOf(r)}return!1}function aa(t,e){return e?Ru.call(t,"is")||!sa(t,"removeAttribute",na):t.localName.includes("-")||t.hasAttribute("is")||"attributeChangedCallback"in t||t.removeAttribute!==na}function ro(t,e,o){let r=fr().formatStructuralError(t,gr(t),o);throw new Ao(r.message,e,t,r.expected,r.received)}function la(t,e,o){var r;let[n,i,a]=ra(t,e),s={},u={},d=qi(),c=d===oo;d!==oo&&a();let y=Vu(o),x=y,N=t;for(;N!==null;){switch(N.nodeType){case Node.ELEMENT_NODE:{let g=N,k=c&&g.localName.includes("-"),T=k&&Zi(g);if((k?!sa(g,"getAttribute",ia):g.getAttribute!==ia)&&a(),c){let S=oo.parseAttributeBindingCount(g);if(S!==null){S>4294967295&&oo.resolveAttributeBindings(g,x,y);for(let A=0;A<S;A++){let D=o[x++];D||ro(N,o,Dn(o.length)),To(D,N,s)}aa(g,T)&&a(),g.removeAttribute("data-fe"),i()}break}let h=d.resolveAttributeBindings(g,x,y);if(h!==null){x=h.nextFactoryPointer;for(let S of h.factoryIndices){let A=o[S];A||ro(N,o,Dn(o.length)),To(A,N,s)}aa(g,!1)&&a(),(r=h.cleanup)===null||r===void 0||r.call(h),i()}break}case 8:{let g=N.data;if(c?g==="fe:e":d.isElementBoundaryStartMarker(N))N.data="",_u(n,o,N,d,c);else{let k;if(c){if(g!=="fe:b")break;k=x++}else{let h=d.resolveContentBinding(g,x,y);if(h===null)break;x=h.nextFactoryPointer,k=h.factoryIndices[0]}let T=o[k];T||ro(N,o,Ji(o.length)),Lu(N,n,T,o,s,u,d,c)}break}}N=n()}return{targets:s,boundaries:u}}function Lu(t,e,o,r,n,i,a,s){let u=e(!0);t.data="",u===null&&ro(t,r,Gi);let d=u,c=0;for(;u!==null;){if(mr(u)){if(s?u.data==="fe:b":a.isContentBindingStartMarker(u.data))c++;else if(s?u.data==="fe:/b":a.isContentBindingEndMarker(u.data)){if(c===0)break;c--}}u=e(!0)}u===null&&ro(t,r,Xi),u.data="",u!==d&&u.previousSibling!==null&&(i[o.targetNodeId]={first:d,last:u.previousSibling}),To(o,u,n)}function _u(t,e,o,r,n){let i=0,a=t(!0);for(;a!==null;){if(mr(a)){if(n?a.data==="fe:e":r.isElementBoundaryStartMarker(a))a.data="",i++;else if((n?a.data==="fe:/e":r.isElementBoundaryEndMarker(a))&&(a.data="",i--===0))return}a=t(!0)}ro(o,e,Yi)}function Vu(t){let e=0;for(;e<t.length&&t[e].targetNodeId==="h";)e++;return e}function To(t,e,o){let r=t.targetNodeId;if(r===void 0)throw new Error("Factory could not be target to the node");o[r]=e}function no(t,e){let o=t.parentNode,r=t,n;for(;r!==e;){if(n=r.nextSibling,!n)throw new Error(`Unmatched first/last child inside "${e.getRootNode().host.nodeName}".`);o.removeChild(r),r=n}o.removeChild(e)}var Io=class{constructor(){this.index=0,this.length=0}get event(){return pt.getEvent()}get isEven(){return this.index%2===0}get isOdd(){return this.index%2!==0}get isFirst(){return this.index===0}get isInMiddle(){return!this.isFirst&&!this.isLast}get isLast(){return this.index===this.length-1}eventDetail(){return this.event.detail}eventTarget(){return this.event.target}},Lt=class extends Io{constructor(e,o,r){super(),this.fragment=e,this.factories=o,this.targets=r,this.behaviors=null,this.unbindables=[],this.source=null,this.isBound=!1,this.sourceLifetime=Bt.unknown,this._skipAttrUpdates=!1,this.isPrerendered=Promise.resolve(!1),this.isHydrated=Promise.resolve(!1),this.context=this,this.firstChild=e.firstChild,this.lastChild=e.lastChild}appendTo(e){e.appendChild(this.fragment)}insertBefore(e){if(this.fragment.hasChildNodes())e.parentNode.insertBefore(this.fragment,e);else{let o=this.lastChild;if(e.previousSibling===o)return;let r=e.parentNode,n=this.firstChild,i;for(;n!==o;)i=n.nextSibling,r.insertBefore(n,e),n=i;r.insertBefore(o,e)}}remove(){let e=this.fragment,o=this.lastChild,r=this.firstChild,n;for(;r!==o;)n=r.nextSibling,e.appendChild(r),r=n;e.appendChild(o)}dispose(){no(this.firstChild,this.lastChild),this.unbind()}onUnbind(e){this.unbindables.push(e)}bind(e,o=this){if(this.source===e&&this.context===o)return;let r=this.behaviors;if(r===null){this.source=e,this.context=o,this.behaviors=r=new Array(this.factories.length);let n=this.factories;for(let i=0,a=n.length;i<a;++i){let s=n[i].createBehavior();s.bind(this),r[i]=s}}else{this.source!==null&&this.evaluateUnbindables(),this.isBound=!1,this.source=e,this.context=o;for(let n=0,i=r.length;n<i;++n)r[n].bind(this)}this.isBound=!0}unbind(){!this.isBound||this.source===null||(this.evaluateUnbindables(),this.source=null,this.context=this,this.isBound=!1)}evaluateUnbindables(){let e=this.unbindables;for(let o=0,r=e.length;o<r;++o)e[o].unbind(this);e.length=0}static disposeContiguousBatch(e){if(e.length!==0){no(e[0].firstChild,e[e.length-1].lastChild);for(let o=0,r=e.length;o<r;++o)e[o].unbind()}}};ze(Lt);w.defineProperty(Lt.prototype,"index");w.defineProperty(Lt.prototype,"length");var ca,_t={unhydrated:"unhydrated",hydrating:"hydrating",hydrated:"hydrated"},_n=class extends Error{constructor(e,o,r,n,i,a){super(e),this.factory=o,this.fragment=r,this.templateString=n,this.expected=i,this.received=a}},Vn=class extends Io{get hydrationStage(){return this._hydrationStage}get targets(){return this._targets}get bindingViewBoundaries(){return this._bindingViewBoundaries}constructor(e,o,r,n){super(),this.firstChild=e,this.lastChild=o,this.sourceTemplate=r,this.hostBindingTarget=n,this[ca]=Co,this.context=this,this.source=null,this.isBound=!1,this.sourceLifetime=Bt.unknown,this.unbindables=[],this.fragment=null,this.behaviors=null,this._hydrationStage=_t.unhydrated,this._bindingViewBoundaries={},this._targets={},this.factories=r.compile().factories}insertBefore(e){if(this.fragment!==null)if(this.fragment.hasChildNodes())e.parentNode.insertBefore(this.fragment,e);else{let o=this.lastChild;if(e.previousSibling===o)return;let r=e.parentNode,n=this.firstChild,i;for(;n!==o;)i=n.nextSibling,r.insertBefore(n,e),n=i;r.insertBefore(o,e)}}appendTo(e){this.fragment!==null&&e.appendChild(this.fragment)}remove(){let e=this.fragment||(this.fragment=document.createDocumentFragment()),o=this.lastChild,r=this.firstChild,n;for(;r!==o;){if(n=r.nextSibling,!n)throw new Error(`Unmatched first/last child inside "${o.getRootNode().host.nodeName}".`);e.appendChild(r),r=n}e.appendChild(o)}bind(e,o=this){if(this.source===e&&this.context===o)return;this.hydrationStage!==_t.hydrated&&(this._hydrationStage=_t.hydrating);let r=this.behaviors;if(r===null){this.source=e,this.context=o;try{let{targets:i,boundaries:a}=la(this.firstChild,this.lastChild,this.factories);this._targets=i,this._bindingViewBoundaries=a}catch(i){if(i instanceof Ao){let a=this.sourceTemplate.html;typeof a!="string"&&(a=a.innerHTML),i.templateString=a}throw i}this.behaviors=r=new Array(this.factories.length);let n=this.factories;for(let i=0,a=n.length;i<a;++i){let s=n[i];if(s.targetNodeId==="h"&&this.hostBindingTarget&&To(s,this.hostBindingTarget,this._targets),s.targetNodeId in this.targets){let u=s.createBehavior();u.bind(this),r[i]=u}else{let u=this.sourceTemplate.html;typeof u!="string"&&(u=u.innerHTML);let d=Ln(this.firstChild,this.lastChild).cloneContents(),c=fr().formatBindingMismatch(s,this.firstChild,this.lastChild,gr(this.firstChild));throw new _n(c.message,s,d,u,c.expected,c.received)}}}else{this.source!==null&&this.evaluateUnbindables(),this.isBound=!1,this.source=e,this.context=o;for(let n=0,i=r.length;n<i;++n)r[n].bind(this)}this.isBound=!0,this._hydrationStage=_t.hydrated}unbind(){!this.isBound||this.source===null||(this.evaluateUnbindables(),this.source=null,this.context=this,this.isBound=!1)}dispose(){no(this.firstChild,this.lastChild),this.unbind()}onUnbind(e){this.unbindables.push(e)}evaluateUnbindables(){let e=this.unbindables;for(let o=0,r=e.length;o<r;++o)e[o].unbind(this);e.length=0}};ca=Co;ze(Vn);function ju(t){return t.create!==void 0}function da(t,e){if(t.nodeType!==8){t.textContent=e;return}let o=t.$fastText;o!==void 0&&(o.textContent=e),e===""?o?.remove():(o===void 0&&(t.$fastText=o=document.createTextNode(e)),o.parentNode!==t.parentNode&&t.parentNode.insertBefore(o,t))}function Wu(t,e,o,r){if(o==null&&(o=""),ju(o)){da(t,"");let n=t.$fastView;if(n===void 0)if(hr(r)&&hr(o)&&r.bindingViewBoundaries[this.targetNodeId]!==void 0&&r.hydrationStage!==_t.hydrated){let i=r.bindingViewBoundaries[this.targetNodeId];n=o.hydrate(i.first,i.last)}else n=o.create();else t.$fastTemplate!==o&&(n.isComposed&&(n.remove(),n.unbind()),n=o.create());n.isComposed?n.needsBindOnly&&(n.needsBindOnly=!1,n.bind(r.source,r.context)):(n.isComposed=!0,n.bind(r.source,r.context),n.insertBefore(t),t.$fastView=n,t.$fastTemplate=o)}else{let n=t.$fastView;if(n!==void 0&&n.isComposed&&(n.isComposed=!1,n.remove(),n.needsBindOnly?n.needsBindOnly=!1:n.unbind()),n===void 0&&hr(r)&&r.hydrationStage!==_t.hydrated){let i=r.bindingViewBoundaries[this.targetNodeId];i!==void 0&&(t.nodeType===8&&i.first===i.last&&i.first.nodeType===3?t.$fastText=i.first:no(i.first,i.last),delete r.bindingViewBoundaries[this.targetNodeId])}da(t,o)}}function qu(t,e,o){var r;let n=`${this.id}-t`,i=(r=t[n])!==null&&r!==void 0?r:t[n]={v:0,cv:Object.create(null)},a=i.cv,s=i.v,u=t[e];if(o!=null&&o.length){let d=o.split(/\s+/);for(let c=0,y=d.length;c<y;++c){let x=d[c];x!==""&&(a[x]=s,u.add(x))}}if(i.v=s+1,s!==0){s-=1;for(let d in a)a[d]===s&&u.remove(d)}}var Uu={[V.attribute]:ft.setAttribute,[V.booleanAttribute]:ft.setBooleanAttribute,[V.property]:(t,e,o)=>t[e]=o,[V.content]:Wu,[V.tokenList]:qu,[V.event]:()=>{}},Ye=class{constructor(e){this.updateTarget=null,this.aspectType=V.content,this.dataBinding=e}createHTML(e){return pr.interpolation(e(this))}createBehavior(){var e;if(this.updateTarget===null){let o=Uu[this.aspectType],r=(e=this.dataBinding.policy)!==null&&e!==void 0?e:this.policy;if(!o)throw le.error(te.unsupportedBindingBehavior);this.data=`${this.id}-d`,this.updateTarget=r.protect(this.targetTagName,this.aspectType,this.targetAspect,o)}return this}bind(e){var o;let r=e.targets[this.targetNodeId];switch(this.aspectType){case V.event:r[this.data]=e,r.addEventListener(this.targetAspect,this,this.dataBinding.options);break;case V.content:e.onUnbind(this);default:{let n=(o=r[this.data])!==null&&o!==void 0?o:r[this.data]=this.dataBinding.createObserver(this,this);n.target=r,n.controller=e;let i=n.bind(e);if(e._skipAttrUpdates&&(this.aspectType===V.attribute||this.aspectType===V.booleanAttribute))break;this.updateTarget(r,this.targetAspect,i,e);break}}}unbind(e){let r=e.targets[this.targetNodeId].$fastView;r!==void 0&&r.isComposed&&(r.unbind(),r.needsBindOnly=!0)}handleEvent(e){let o=e.currentTarget[this.data];if(o.isBound){pt.setEvent(e);let r=this.dataBinding.evaluate(o.source,o.context);pt.setEvent(null),r!==!0&&e.preventDefault()}}handleChange(e,o){let r=o.controller;if(!r.isBound)return;let n=o.target;this.updateTarget(n,this.targetAspect,o.bind(r),r)}};Pe.define(Ye,{aspected:!0});var fa=(t,e)=>`${t}.${e}`,ua={},at={index:0,node:null};function pa(t){t.startsWith("fast-")||le.warn(te.hostBindingWithoutHost,{name:t})}var Gu=new Proxy(document.createElement("div"),{get(t,e){pa(e);let o=Reflect.get(t,e);return nt(o)?o.bind(t):o},set(t,e,o){return pa(e),Reflect.set(t,e,o)}}),jn=class{constructor(e,o,r){this.fragment=e,this.directives=o,this.policy=r,this.proto=null,this.nodeIds=new Set,this.descriptors={},this.factories=[]}addFactory(e,o,r,n,i){var a,s;this.nodeIds.has(r)||(this.nodeIds.add(r),this.addTargetDescriptor(o,r,n)),e.id=(a=e.id)!==null&&a!==void 0?a:Bo(),e.targetNodeId=r,e.targetTagName=i,e.policy=(s=e.policy)!==null&&s!==void 0?s:this.policy,this.factories.push(e)}freeze(){return this.proto=Object.create(null,this.descriptors),this}addTargetDescriptor(e,o,r){let n=this.descriptors;if(o==="r"||o==="h"||n[o])return;if(!n[e]){let a=e.lastIndexOf("."),s=e.substring(0,a),u=parseInt(e.substring(a+1),10);this.addTargetDescriptor(s,e,u)}let i=ua[o];if(!i){let a=`_${o}`;ua[o]=i={get(){var s;return(s=this[a])!==null&&s!==void 0?s:this[a]=this[e].childNodes[r]}}}n[o]=i}createView(e){let o=this.fragment.cloneNode(!0),r=Object.create(this.proto);r.r=o,r.h=e??Gu;for(let n of this.nodeIds)Reflect.get(r,n);return new Lt(o,this.factories,r)}};function ga(t,e,o,r,n,i=!1){let a=o.attributes,s=t.directives;for(let u=0,d=a.length;u<d;++u){let c=a[u],y=c.value,x=Po.parse(y,s),N=null;x===null?i&&(N=new Ye(tr(()=>y,t.policy)),Pe.assignAspect(N,c.name)):N=br.aggregate(x,t.policy),N!==null&&(o.removeAttributeNode(c),u--,d--,t.addFactory(N,e,r,n,o.tagName))}}function Xu(t,e,o,r,n){let i=Po.parse(e.textContent,t.directives);if(i===null)return at.node=e.nextSibling,at.index=n+1,at;let a,s=a=e;for(let u=0,d=i.length;u<d;++u){let c=i[u];if(u!==0&&(n++,r=fa(o,n),a=s.parentNode.insertBefore(document.createTextNode(""),s.nextSibling)),we(c))a.textContent=c;else{if(Pe.assignAspect(c),c instanceof Ye){let y=document.createComment("");a.parentNode.replaceChild(y,a),a=y}else a.textContent=" ";t.addFactory(c,o,r,n,null)}s=a}return at.index=n+1,at.node=s.nextSibling,at}function ma(t,e,o){let r=0,n=e.firstChild;for(;n;){let i=Yu(t,o,n,r);n=i.node,r=i.index}}function Yu(t,e,o,r){let n=fa(e,r);switch(o.nodeType){case 1:ga(t,e,o,n,r),ma(t,o,n);break;case 3:return Xu(t,o,e,n,r);case 8:{let i=Po.parse(o.data,t.directives);i!==null&&t.addFactory(br.aggregate(i),e,n,r,null);break}}return at.index=r+1,at.node=o.nextSibling,at}function Ku(t,e){if(!t||t.nodeType!==8&&t.nodeType!==3)return!1;let o=Po.parse(t.data,e);return o!==null&&(t.nodeType===8||!we(o[0]))}var ha="TEMPLATE",br={compile(t,e,o=ft.policy){let r;if(we(t)){r=document.createElement(ha),r.innerHTML=o.createHTML(t);let a=r.content.firstElementChild;a!==null&&a.tagName===ha&&(r=a)}else r=t;!r.content.firstChild&&!r.content.lastChild&&r.content.appendChild(document.createComment(""));let n=document.adoptNode(r.content),i=new jn(n,e,o);return ga(i,"",r,"h",0,!0),(Ku(n.firstChild,e)||n.childNodes.length===1&&Object.keys(e).length>0)&&n.insertBefore(document.createComment(""),n.firstChild),ma(i,n,"r"),at.node=null,i.freeze()},setDefaultStrategy(t){this.compile=t},aggregate(t,e=ft.policy){if(t.length===1)return t[0];let o,r=!1,n,i=t.length,a=t.map(d=>we(d)?()=>d:(o=d.sourceAspect||o,r=r||d.dataBinding.isVolatile,n=n||d.dataBinding.policy,d.dataBinding.evaluate)),s=(d,c)=>{let y="";for(let x=0;x<i;++x)y+=a[x](d,c);return y},u=new Ye(or(s,n??e,r));return Pe.assignAspect(u,o),u}};var zo=class extends Rt{bind(e){e.source[this.options]=e.targets[this.targetNodeId]}};Pe.define(zo);var K=t=>new zo(t);var Ju=/([ \x09\x0a\x0c\x0d])([^\0-\x1F\x7F-\x9F "'>=/]+)([ \x09\x0a\x0c\x0d]*=[ \x09\x0a\x0c\x0d]*(?:[^ \x09\x0a\x0c\x0d"'`<>=]*|"[^"]*|'[^']*))$/,Qu=Object.create(null),Ke=class{constructor(e,o=Qu){this.html=e,this.factories=o}createHTML(e){let o=this.factories;for(let r in o)e(o[r]);return this.html}};Ke.empty=new Ke("");Pe.define(Ke);function Zu(t,e,o,r=Pe.getForInstance(t)){if(r.aspected){let n=Ju.exec(e);n!==null&&Pe.assignAspect(t,n[2])}return t.createHTML(o)}var Eo=class t{constructor(e,o={},r){this.policy=r,this.result=null,this.html=e,this.factories=o}compile(){return this.result===null&&(this.result=br.compile(this.html,this.factories,this.policy)),this.result}inline(){return new Ke(we(this.html)?this.html:this.html.innerHTML,this.factories)}withPolicy(e){if(this.result)throw le.error(te.cannotSetTemplatePolicyAfterCompilation);if(this.policy)throw le.error(te.onlySetTemplatePolicyOnce);return this.policy=e,this}render(e,o,r){let n=this.create(r);return n.bind(e),n.appendTo(o),n}create(e){return this.compile().createView(e)}static create(e,o,r){let n="",i=Object.create(null),a=s=>{var u;let d=(u=s.id)!==null&&u!==void 0?u:s.id=Bo();return i[d]=s,d};for(let s=0,u=e.length-1;s<u;++s){let d=e[s],c=o[s],y;if(n+=d,nt(c))c=new Ye(or(c));else if(c instanceof wt)c=new Ye(c);else if(!(y=Pe.getForInstance(c))){let x=c;c=new Ye(tr(()=>x))}n+=Zu(c,d,a,y)}return new t(n+e[e.length-1],i,r)}};ze(Eo);var $=((t,...e)=>{if(Array.isArray(t)&&Array.isArray(t.raw))return Eo.create(t,e);throw le.error(te.directCallToHTMLTagNotAllowed)});$.partial=t=>new Ke(t);var ba="slotchange",Oo=class extends No{observe(e){e.addEventListener(ba,this)}disconnect(e){e.removeEventListener(ba,this)}getNodes(e){return e.assignedNodes(this.options)}handleEvent(e){let o=e.currentTarget;this.updateTarget(this.getSource(o),this.computeNodes(o))}};Pe.define(Oo);function ce(t){return we(t)&&(t={property:t}),new Oo(t)}var ep=":host([hidden]){display:none}";function I(t){return`${ep}:host{display:${t}}`}var j="var(--colorNeutralForeground1)",vr="var(--colorNeutralForeground1Hover)",va="var(--colorNeutralForeground1Pressed)";var Je="var(--colorNeutralForeground2)",yr="var(--colorNeutralForeground2Hover)",xr="var(--colorNeutralForeground2Pressed)";var Wn="var(--colorNeutralForeground2BrandHover)",qn="var(--colorNeutralForeground2BrandPressed)";var q="var(--colorNeutralForeground3)",ya="var(--colorNeutralForeground3Hover)",xa="var(--colorNeutralForeground3Pressed)";var io="var(--colorNeutralForeground4)";var U="var(--colorNeutralForegroundDisabled)";var ka="var(--colorCompoundBrandForeground1Hover)";var gt="var(--colorNeutralForegroundOnBrand)",We="var(--colorNeutralForegroundInverted)",Sa="var(--colorNeutralForegroundInvertedHover)",$a="var(--colorNeutralForegroundInvertedPressed)";var kr="var(--colorNeutralForegroundStaticInverted)";var Ho="var(--colorBrandForeground1)",wa="var(--colorBrandForeground2)";var Ba="var(--colorNeutralForeground1Static)";var M="var(--colorNeutralBackground1)",Sr="var(--colorNeutralBackground1Hover)",$r="var(--colorNeutralBackground1Pressed)";var mt="var(--colorNeutralBackground3)";var Pa="var(--colorNeutralBackground4)";var Na="var(--colorNeutralBackground5)";var Fa="var(--colorNeutralBackground6)";var wr="var(--colorNeutralBackgroundInverted)";var Ca="var(--colorSubtleBackground)",Br="var(--colorSubtleBackgroundHover)",Do="var(--colorSubtleBackgroundPressed)";var xe="var(--colorTransparentBackground)",Un="var(--colorTransparentBackgroundHover)",Gn="var(--colorTransparentBackgroundPressed)";var st="var(--colorNeutralBackgroundDisabled)";var Xn="var(--colorBackgroundOverlay)";var Pr="var(--colorBrandBackground)",Aa="var(--colorBrandBackgroundHover)",Ta="var(--colorBrandBackgroundPressed)";var Vt="var(--colorCompoundBrandBackground)",jt="var(--colorCompoundBrandBackgroundHover)",Wt="var(--colorCompoundBrandBackgroundPressed)",Yn="var(--colorBrandBackgroundStatic)",Ia="var(--colorBrandBackground2)";var Ne="var(--colorNeutralStrokeAccessible)",Qe="var(--colorNeutralStrokeAccessibleHover)",Ze="var(--colorNeutralStrokeAccessiblePressed)";var Re="var(--colorNeutralStroke1)",et="var(--colorNeutralStroke1Hover)",Nt="var(--colorNeutralStroke1Pressed)";var ao="var(--colorNeutralStroke2)",za="var(--colorNeutralStroke3)";var Ea="var(--colorNeutralStrokeOnBrand2)";var Nr="var(--colorBrandStroke1)",Fr="var(--colorBrandStroke2)";var ke="var(--colorCompoundBrandStroke)",Oa="var(--colorCompoundBrandStrokeHover)",Cr="var(--colorCompoundBrandStrokePressed)",ue="var(--colorNeutralStrokeDisabled)";var G="var(--colorTransparentStroke)",so="var(--colorTransparentStrokeInteractive)";var Ar="var(--colorStrokeFocus1)",Fe="var(--colorStrokeFocus2)",Ha="var(--colorNeutralShadowAmbient)",Da="var(--colorNeutralShadowKey)";var Tr="var(--colorPaletteRedBackground1)",Ma="var(--colorPaletteRedBackground2)",Ra="var(--colorPaletteRedBackground3)";var Ir="var(--colorPaletteRedBorder1)",Mo="var(--colorPaletteRedBorder2)",zr="var(--colorPaletteRedForeground1)",La="var(--colorPaletteRedForeground2)",Kn="var(--colorPaletteRedForeground3)";var Er="var(--colorPaletteGreenBackground1)";var _a="var(--colorPaletteGreenBackground3)";var Va="var(--colorPaletteGreenBorder1)",ja="var(--colorPaletteGreenBorder2)",Wa="var(--colorPaletteGreenForeground1)",qa="var(--colorPaletteGreenForeground2)",Ua="var(--colorPaletteGreenForeground3)";var Or="var(--colorPaletteDarkOrangeBackground1)";var Ga="var(--colorPaletteDarkOrangeBackground3)";var Hr="var(--colorPaletteDarkOrangeBorder1)";var Xa="var(--colorPaletteDarkOrangeForeground1)";var Jn="var(--colorPaletteDarkOrangeForeground3)",Ya="var(--colorPaletteYellowBackground1)";var Ka="var(--colorPaletteYellowBackground3)";var Ja="var(--colorPaletteYellowBorder1)";var Dr="var(--colorPaletteYellowForeground2)";var Qa="var(--colorPaletteMarigoldBackground2)";var Za="var(--colorPaletteMarigoldForeground2)";var es="var(--colorPaletteAnchorBackground2)";var ts="var(--colorPaletteAnchorForeground2)",os="var(--colorPaletteBeigeBackground2)";var rs="var(--colorPaletteBeigeForeground2)",ns="var(--colorPaletteBlueBackground2)";var is="var(--colorPaletteBlueForeground2)",as="var(--colorPaletteBrassBackground2)";var ss="var(--colorPaletteBrassForeground2)",ls="var(--colorPaletteBrownBackground2)";var cs="var(--colorPaletteBrownForeground2)",ds="var(--colorPaletteCornflowerBackground2)";var us="var(--colorPaletteCornflowerForeground2)",ps="var(--colorPaletteCranberryBackground2)";var hs="var(--colorPaletteCranberryForeground2)",fs="var(--colorPaletteDarkGreenBackground2)";var gs="var(--colorPaletteDarkGreenForeground2)",ms="var(--colorPaletteDarkRedBackground2)";var bs="var(--colorPaletteDarkRedForeground2)",vs="var(--colorPaletteForestBackground2)";var ys="var(--colorPaletteForestForeground2)",xs="var(--colorPaletteGoldBackground2)";var ks="var(--colorPaletteGoldForeground2)",Ss="var(--colorPaletteGrapeBackground2)";var $s="var(--colorPaletteGrapeForeground2)",ws="var(--colorPaletteLavenderBackground2)";var Bs="var(--colorPaletteLavenderForeground2)",Ps="var(--colorPaletteLightTealBackground2)";var Ns="var(--colorPaletteLightTealForeground2)",Fs="var(--colorPaletteLilacBackground2)";var Cs="var(--colorPaletteLilacForeground2)",As="var(--colorPaletteMagentaBackground2)";var Ts="var(--colorPaletteMagentaForeground2)",Is="var(--colorPaletteMinkBackground2)";var zs="var(--colorPaletteMinkForeground2)",Es="var(--colorPaletteNavyBackground2)";var Os="var(--colorPaletteNavyForeground2)",Hs="var(--colorPalettePeachBackground2)";var Ds="var(--colorPalettePeachForeground2)",Ms="var(--colorPalettePinkBackground2)";var Rs="var(--colorPalettePinkForeground2)",Ls="var(--colorPalettePlatinumBackground2)";var _s="var(--colorPalettePlatinumForeground2)",Vs="var(--colorPalettePlumBackground2)";var js="var(--colorPalettePlumForeground2)",Ws="var(--colorPalettePumpkinBackground2)";var qs="var(--colorPalettePumpkinForeground2)",Us="var(--colorPalettePurpleBackground2)";var Gs="var(--colorPalettePurpleForeground2)",Xs="var(--colorPaletteRoyalBlueBackground2)";var Ys="var(--colorPaletteRoyalBlueForeground2)",Ks="var(--colorPaletteSeafoamBackground2)";var Js="var(--colorPaletteSeafoamForeground2)",Qs="var(--colorPaletteSteelBackground2)";var Zs="var(--colorPaletteSteelForeground2)",el="var(--colorPaletteTealBackground2)";var tl="var(--colorPaletteTealForeground2)";var lo="var(--borderRadiusNone)",Ce="var(--borderRadiusSmall)",z="var(--borderRadiusMedium)",Mr="var(--borderRadiusLarge)",ol="var(--borderRadiusXLarge)";var he="var(--borderRadiusCircular)",F="var(--fontFamilyBase)";var qt="var(--fontSizeBase100)",X="var(--fontSizeBase200)",oe="var(--fontSizeBase300)",fe="var(--fontSizeBase400)",co="var(--fontSizeBase500)",uo="var(--fontSizeBase600)",rl="var(--fontSizeHero700)",nl="var(--fontSizeHero800)",il="var(--fontSizeHero900)",al="var(--fontSizeHero1000)",Q="var(--fontWeightRegular)";var ee="var(--fontWeightSemibold)",Rr="var(--fontWeightBold)",Ro="var(--lineHeightBase100)",Z="var(--lineHeightBase200)",re="var(--lineHeightBase300)",Se="var(--lineHeightBase400)",sl="var(--lineHeightBase500)",ll="var(--lineHeightBase600)",cl="var(--lineHeightHero700)",dl="var(--lineHeightHero800)",ul="var(--lineHeightHero900)",pl="var(--lineHeightHero1000)",po="var(--shadow2)",ho="var(--shadow4)",hl="var(--shadow8)",Lr="var(--shadow16)",fl="var(--shadow28)",gl="var(--shadow64)";var O="var(--strokeWidthThin)",ne="var(--strokeWidthThick)",Ae="var(--strokeWidthThicker)",Lo="var(--strokeWidthThickest)";var ie="var(--spacingHorizontalXXS)",pe="var(--spacingHorizontalXS)",ge="var(--spacingHorizontalSNudge)",lt="var(--spacingHorizontalS)",Te="var(--spacingHorizontalMNudge)",se="var(--spacingHorizontalM)",ml="var(--spacingHorizontalL)",bl="var(--spacingHorizontalXL)",vl="var(--spacingHorizontalXXL)";var _o="var(--spacingVerticalXXS)",ct="var(--spacingVerticalXS)",Ft="var(--spacingVerticalSNudge)",tt="var(--spacingVerticalS)",fo="var(--spacingVerticalMNudge)",yl="var(--spacingVerticalM)",xl="var(--spacingVerticalL)";var go="var(--durationUltraFast)",Vo="var(--durationFaster)";var Ct="var(--durationNormal)",Qn="var(--durationGentle)",kl="var(--durationSlow)",Zn="var(--durationSlower)",jo="var(--durationUltraSlow)",Sl="var(--curveAccelerateMax)",ot="var(--curveAccelerateMid)",$l="var(--curveAccelerateMin)",_r="var(--curveDecelerateMax)",rt="var(--curveDecelerateMid)",wl="var(--curveDecelerateMin)",Bl="var(--curveEasyEaseMax)",At="var(--curveEasyEase)",Vr="var(--curveLinear)";var Tt={fastOutSlowInMax:_r,fastOutSlowInMid:rt,fastOutSlowInMin:wl,slowOutFastInMax:Sl,slowOutFastInMid:ot,slowOutFastInMin:$l,fastEase:Bl,normalEase:At,nullEasing:Vr},Pl=v`
  ${I("inline-grid")} :host {
    position: relative;
    place-items: center;
    place-content: center;
    grid-template: 1fr / 1fr;
    flex-shrink: 0;
    width: 32px;
    height: 32px;
    font-family: ${F};
    font-weight: ${ee};
    font-size: ${oe};
    border-radius: ${he};
    color: ${q};
    background-color: ${Fa};
    contain: layout style;
  }

  .monogram,
  .default-icon {
    grid-area: 1 / 1 / -1 / -1;
  }

  .monogram:empty {
    display: none;
  }

  .default-slot:is(.has-slotted, :has-slotted) ~ .default-icon,
  .default-slot:is(.has-slotted, :has-slotted) ~ .monogram,
  :host(:is([name]):not([name=''])) .default-icon,
  :host(:is([initials]):not([initials=''])) .default-icon {
    display: none;
  }

  .default-icon,
  ::slotted(svg) {
    width: 20px;
    height: 20px;
    font-size: 20px;
  }

  ::slotted(img) {
    box-sizing: border-box;
    width: 100%;
    height: 100%;
    border-radius: ${he};
  }

  ::slotted([slot='badge']) {
    position: absolute;
    bottom: 0;
    right: 0;
    box-shadow: 0 0 0 ${O} ${M};
  }

  :host([size='64']) ::slotted([slot='badge']),
  :host([size='72']) ::slotted([slot='badge']),
  :host([size='96']) ::slotted([slot='badge']),
  :host([size='120']) ::slotted([slot='badge']),
  :host([size='128']) ::slotted([slot='badge']) {
    box-shadow: 0 0 0 ${ne} ${M};
  }

  :host([size='16']),
  :host([size='20']),
  :host([size='24']) {
    font-size: ${qt};
    font-weight: ${Q};
  }

  :host([size='16']) {
    width: 16px;
    height: 16px;
  }

  :host([size='20']) {
    width: 20px;
    height: 20px;
  }

  :host([size='24']) {
    width: 24px;
    height: 24px;
  }

  :host([size='16']) .default-icon,
  :host([size='16']) ::slotted(svg) {
    width: 12px;
    height: 12px;
    font-size: 12px;
  }

  :host([size='20']) .default-icon,
  :host([size='24']) .default-icon,
  :host([size='20']) ::slotted(svg),
  :host([size='24']) ::slotted(svg) {
    width: 16px;
    height: 16px;
    font-size: 16px;
  }

  :host([size='28']) {
    width: 28px;
    height: 28px;
    font-size: ${X};
  }

  :host([size='36']) {
    width: 36px;
    height: 36px;
  }

  :host([size='40']) {
    width: 40px;
    height: 40px;
  }

  :host([size='48']),
  :host([size='56']) {
    font-size: ${fe};
  }

  :host([size='48']) {
    width: 48px;
    height: 48px;
  }

  :host([size='48']) .default-icon,
  :host([size='48']) ::slotted(svg) {
    width: 24px;
    height: 24px;
    font-size: 24px;
  }

  :host([size='56']) {
    width: 56px;
    height: 56px;
  }

  :host([size='56']) .default-icon,
  :host([size='56']) ::slotted(svg) {
    width: 28px;
    height: 28px;
    font-size: 28px;
  }

  :host([size='64']),
  :host([size='72']),
  :host([size='96']) {
    font-size: ${co};
  }

  :host([size='64']) .default-icon,
  :host([size='72']) .default-icon,
  :host([size='64']) ::slotted(svg),
  :host([size='72']) ::slotted(svg) {
    width: 32px;
    height: 32px;
    font-size: 32px;
  }

  :host([size='64']) {
    width: 64px;
    height: 64px;
  }

  :host([size='72']) {
    width: 72px;
    height: 72px;
  }

  :host([size='96']) {
    width: 96px;
    height: 96px;
  }

  :host([size='96']) .default-icon,
  :host([size='120']) .default-icon,
  :host([size='128']) .default-icon,
  :host([size='96']) ::slotted(svg),
  :host([size='120']) ::slotted(svg),
  :host([size='128']) ::slotted(svg) {
    width: 48px;
    height: 48px;
    font-size: 48px;
  }

  :host([size='120']),
  :host([size='128']) {
    font-size: ${uo};
  }

  :host([size='120']) {
    width: 120px;
    height: 120px;
  }

  :host([size='128']) {
    width: 128px;
    height: 128px;
  }

  :host([shape='square']) {
    border-radius: ${z};
  }

  :host([shape='square'][size='20']),
  :host([shape='square'][size='24']) {
    border-radius: ${Ce};
  }

  :host([shape='square'][size='56']),
  :host([shape='square'][size='64']),
  :host([shape='square'][size='72']) {
    border-radius: ${Mr};
  }
  :host([shape='square'][size='96']),
  :host([shape='square'][size='120']),
  :host([shape='square'][size='128']) {
    border-radius: ${ol};
  }

  :host([data-color='brand']) {
    color: ${kr};
    background-color: ${Yn};
  }

  :host([data-color='dark-red']) {
    color: ${bs};
    background-color: ${ms};
  }

  :host([data-color='cranberry']) {
    color: ${hs};
    background-color: ${ps};
  }

  :host([data-color='red']) {
    color: ${La};
    background-color: ${Ma};
  }

  :host([data-color='pumpkin']) {
    color: ${qs};
    background-color: ${Ws};
  }

  :host([data-color='peach']) {
    color: ${Ds};
    background-color: ${Hs};
  }

  :host([data-color='marigold']) {
    color: ${Za};
    background-color: ${Qa};
  }

  :host([data-color='gold']) {
    color: ${ks};
    background-color: ${xs};
  }

  :host([data-color='brass']) {
    color: ${ss};
    background-color: ${as};
  }

  :host([data-color='brown']) {
    color: ${cs};
    background-color: ${ls};
  }

  :host([data-color='forest']) {
    color: ${ys};
    background-color: ${vs};
  }

  :host([data-color='seafoam']) {
    color: ${Js};
    background-color: ${Ks};
  }

  :host([data-color='dark-green']) {
    color: ${gs};
    background-color: ${fs};
  }

  :host([data-color='light-teal']) {
    color: ${Ns};
    background-color: ${Ps};
  }

  :host([data-color='teal']) {
    color: ${tl};
    background-color: ${el};
  }

  :host([data-color='steel']) {
    color: ${Zs};
    background-color: ${Qs};
  }

  :host([data-color='blue']) {
    color: ${is};
    background-color: ${ns};
  }

  :host([data-color='royal-blue']) {
    color: ${Ys};
    background-color: ${Xs};
  }

  :host([data-color='cornflower']) {
    color: ${us};
    background-color: ${ds};
  }

  :host([data-color='navy']) {
    color: ${Os};
    background-color: ${Es};
  }

  :host([data-color='lavender']) {
    color: ${Bs};
    background-color: ${ws};
  }

  :host([data-color='purple']) {
    color: ${Gs};
    background-color: ${Us};
  }

  :host([data-color='grape']) {
    color: ${$s};
    background-color: ${Ss};
  }

  :host([data-color='lilac']) {
    color: ${Cs};
    background-color: ${Fs};
  }

  :host([data-color='pink']) {
    color: ${Rs};
    background-color: ${Ms};
  }

  :host([data-color='magenta']) {
    color: ${Ts};
    background-color: ${As};
  }

  :host([data-color='plum']) {
    color: ${js};
    background-color: ${Vs};
  }

  :host([data-color='beige']) {
    color: ${rs};
    background-color: ${os};
  }

  :host([data-color='mink']) {
    color: ${zs};
    background-color: ${Is};
  }

  :host([data-color='platinum']) {
    color: ${_s};
    background-color: ${Ls};
  }

  :host([data-color='anchor']) {
    color: ${ts};
    background-color: ${es};
  }

  :host([active]) {
    /* Work-around for text pixel snapping at the end of the animation */
    transform: perspective(1px);
    transition-property: transform, opacity;
    transition-duration: ${jo}, ${Vo};
    transition-delay: ${Tt.fastEase}, ${Tt.nullEasing};
  }

  :host([active])::before {
    content: '';
    position: absolute;
    top: 0;
    left: 0;
    bottom: 0;
    right: 0;
    border-radius: inherit;
    transition-property: margin, opacity;
    transition-duration: ${jo}, ${Zn};
    transition-delay: ${Tt.fastEase}, ${Tt.nullEasing};
  }
  :host([active])::before {
    box-shadow: ${hl};
    border-style: solid;
    border-color: ${Yn};
  }

  :host([active][appearance='shadow'])::before {
    border-style: none;
    border-color: none;
  }

  :host([active]:not([appearance='shadow']))::before {
    margin: calc(-2 * ${ne});
    border-width: ${ne};
  }

  :host([size='56'][active]:not([appearance='shadow']))::before,
  :host([size='64'][active]:not([appearance='shadow']))::before {
    margin: calc(-2 * ${Ae});
    border-width: ${Ae};
  }

  :host([size='72'][active]:not([appearance='shadow']))::before,
  :host([size='96'][active]:not([appearance='shadow']))::before,
  :host([size='120'][active]:not([appearance='shadow']))::before,
  :host([size='128'][active]:not([appearance='shadow']))::before {
    margin: calc(-2 * ${Lo});
    border-width: ${Lo};
  }

  :host([size='20'][active][appearance])::before,
  :host([size='24'][active][appearance])::before,
  :host([size='28'][active][appearance])::before {
    box-shadow: ${ho};
  }

  :host([size='56'][active][appearance])::before,
  :host([size='64'][active][appearance])::before {
    box-shadow: ${Lr};
  }

  :host([size='72'][active][appearance])::before,
  :host([size='96'][active][appearance])::before,
  :host([size='120'][active][appearance])::before,
  :host([size='128'][active][appearance])::before {
    box-shadow: ${fl};
  }

  :host([active][appearance='ring'])::before {
    box-shadow: none;
  }

  :host([active='inactive']) {
    opacity: 0.8;
    transform: scale(0.875);
    transition-property: transform, opacity;
    transition-duration: ${jo}, ${Vo};
    transition-delay: ${Tt.fastOutSlowInMin}, ${Tt.nullEasing};
  }

  :host([active='inactive'])::before {
    margin: 0;
    opacity: 0;
    transition-property: margin, opacity;
    transition-duration: ${jo}, ${Zn};
    transition-delay: ${Tt.fastOutSlowInMin}, ${Tt.nullEasing};
  }

  @media screen and (prefers-reduced-motion: reduce) {
    :host([active]) {
      transition-duration: 0.01ms;
    }

    :host([active])::before {
      transition-duration: 0.01ms;
      transition-delay: 0.01ms;
    }
  }
`;var tp=$`<svg
  width="1em"
  height="1em"
  viewBox="0 0 20 20"
  class="default-icon"
  fill="currentcolor"
  aria-hidden="true"
>
  <path
    d="M10 2a4 4 0 100 8 4 4 0 000-8zM7 6a3 3 0 116 0 3 3 0 01-6 0zm-2 5a2 2 0 00-2 2c0 1.7.83 2.97 2.13 3.8A9.14 9.14 0 0010 18c1.85 0 3.58-.39 4.87-1.2A4.35 4.35 0 0017 13a2 2 0 00-2-2H5zm-1 2a1 1 0 011-1h10a1 1 0 011 1c0 1.3-.62 2.28-1.67 2.95A8.16 8.16 0 0110 17a8.16 8.16 0 01-4.33-1.05A3.36 3.36 0 014 13z"
  ></path>
</svg>`;function op(){return $`
    <slot class="default-slot" ${ce("slottedDefaults")} ${K("defaultSlot")}></slot>
    <span class="monogram" ${K("monogram")}>${t=>t.initials}</span>
    ${tp}
    <slot name="badge"></slot>
  `}var Nl=op();var Fl={name:pi,registry:m.registry,styles:Pl,template:Nl};function l(t,e,o,r){var n=arguments.length,i=n<3?e:r===null?r=Object.getOwnPropertyDescriptor(e,o):r,a;if(typeof Reflect=="object"&&typeof Reflect.decorate=="function")i=Reflect.decorate(t,e,o,r);else for(var s=t.length-1;s>=0;s--)(a=t[s])&&(i=(n<3?a(i):n>3?a(e,o,i):a(e,o))||i);return n>3&&i&&Object.defineProperty(e,o,i),i}var rp=/[\(\[\{][^\)\]\}]*[\)\]\}]/g,np=/[\0-\u001F\!-/:-@\[-`\{-\u00BF\u0250-\u036F\uD800-\uFFFF]/g,ip=/^(?:\d[\d\s]*\d|\d[\d\s]*(?:ext|x)\s*\d+)$/i,ap=/\s+/g,sp=/[\u0600-\u06FF\u0750-\u077F\u08A0-\u08FF\u1100-\u11FF\u3130-\u318F\uA960-\uA97F\uAC00-\uD7AF\uD7B0-\uD7FF\u3040-\u309F\u30A0-\u30FF\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF]|[\uD840-\uD869][\uDC00-\uDED6]/;function lp(t,e,o){let r="",n=t.split(" ");return n.length!==0&&(r+=n[0].charAt(0).toUpperCase()),o||(n.length===2?r+=n[1].charAt(0).toUpperCase():n.length===3&&(r+=n[2].charAt(0).toUpperCase())),e&&r.length>1?r.charAt(1)+r.charAt(0):r}function cp(t){return t=t.replace(rp,""),t=t.replace(np,""),t=t.replace(ap," "),t=t.trim(),t}function jr(t,e,o){return!t||(t=cp(t),sp.test(t)||!o?.allowPhoneInitials&&ip.test(t))?"":lp(t,e,o?.firstInitialOnly)}var bt=class extends C{defaultSlotChanged(){if(!CSS.supports("selector(:has-slotted)")){let e=this.defaultSlot.assignedElements();this.defaultSlot.classList.toggle("has-slotted",e.length>0)}L.enqueue(()=>{this.cleanupSlottedContent()})}monogramChanged(){this.updateMonogram()}slottedDefaultsChanged(){this.defaultSlot&&this.cleanupSlottedContent()}nameChanged(){this.updateMonogram()}initialsChanged(){this.updateMonogram()}constructor(){super(),this.slottedDefaults=[],this.elementInternals=this.attachInternals(),this.elementInternals.role="img"}generateInitials(){return this.initials||jr(this.name,window.getComputedStyle(this).direction==="rtl")}updateMonogram(){this.monogram&&(this.monogram.textContent=this.generateInitials()??"")}cleanupSlottedContent(){this.normalize(),CSS.supports("selector(:has-slotted)")||this.defaultSlot.classList.toggle("has-slotted",!!this.slottedDefaults.length),this.innerText.trim()||this.slottedDefaults.forEach(e=>{e.nodeType===Node.TEXT_NODE&&e.remove()})}};l([B],bt.prototype,"defaultSlot",void 0);l([B],bt.prototype,"monogram",void 0);l([B],bt.prototype,"slottedDefaults",void 0);l([p],bt.prototype,"name",void 0);l([p],bt.prototype,"initials",void 0);var Ut=class t extends bt{handleChange(e,o){switch(o){case"color":case"colorId":this.generateColor();break;default:break}}generateInitials(){if(!this.name&&!this.initials)return;let e=this.size??32;return this.initials||jr(this.name,window.getComputedStyle(this).direction==="rtl",{firstInitialOnly:e<=16})}generateColor(){let e=this.color===bn.colorful,o=this.currentColor;this.currentColor=e&&this.colorId?this.colorId:e?t.colors[dp(this.name??"")%t.colors.length]:this.color??bn.neutral,this.setAttribute("data-color",this.currentColor)}static{this.colors=Object.values(mn)}connectedCallback(){super.connectedCallback(),w.getNotifier(this).subscribe(this),this.generateColor()}disconnectedCallback(){super.disconnectedCallback(),w.getNotifier(this).unsubscribe(this)}};l([p({converter:Be})],Ut.prototype,"size",void 0);l([p],Ut.prototype,"color",void 0);l([p({attribute:"color-id"})],Ut.prototype,"colorId",void 0);var dp=t=>{let e=0;for(let o=t.length-1;o>=0;o--){let r=t.charCodeAt(o),n=o%8;e^=(r<<n)+(r>>8-n)}return e};Ut.define(Fl);var Cl=`${m.prefix}-badge`;var Wr=v.partial`
  ${I("inline-flex")} :host {
    position: relative;
    box-sizing: border-box;
    align-items: center;
    justify-content: center;
    font-family: ${F};
    font-weight: ${ee};
    font-size: ${X};
    line-height: ${Z};
    min-width: 20px;
    height: 20px;
    padding-inline: calc(${pe} + ${ie});
    border-radius: ${he};
    border-color: ${G};
    background-color: ${Pr};
    color: ${gt};
    contain: content;
  }

  ::slotted(svg) {
    font-size: 12px;
  }

  :host(:not([appearance='ghost']))::after {
    position: absolute;
    content: '';
    top: 0;
    left: 0;
    bottom: 0;
    right: 0;
    border-style: solid;
    border-width: ${O};
    border-color: inherit;
    border-radius: inherit;
  }
`,qr=v.partial`
  :host([size='tiny']) {
    width: 6px;
    height: 6px;
    font-size: 4px;
    line-height: 4px;
    padding-inline: 0;
    min-width: unset;
  }
  :host([size='tiny']) ::slotted(svg) {
    font-size: 6px;
  }
  :host([size='extra-small']) {
    width: 10px;
    height: 10px;
    font-size: 6px;
    line-height: 6px;
    padding-inline: 0;
    min-width: unset;
  }
  :host([size='extra-small']) ::slotted(svg) {
    font-size: 10px;
  }
  :host([size='small']) {
    min-width: 16px;
    height: 16px;
    font-size: ${qt};
    line-height: ${Ro};
    padding-inline: calc(${ie} + ${ie});
  }
  :host([size='small']) ::slotted(svg) {
    font-size: 12px;
  }
  :host([size='large']) {
    min-width: 24px;
    height: 24px;
    font-size: ${X};
    line-height: ${Z};
    padding-inline: calc(${pe} + ${ie});
  }
  :host([size='large']) ::slotted(svg) {
    font-size: 16px;
  }
  :host([size='extra-large']) {
    min-width: 32px;
    height: 32px;
    font-size: ${X};
    line-height: ${Z};
    padding-inline: calc(${ge} + ${ie});
  }
  :host([size='extra-large']) ::slotted(svg) {
    font-size: 20px;
  }
`,Ur=v.partial`
  :host([color='danger']) {
    background-color: ${Ra};
    color: ${gt};
  }

  :host([color='important']) {
    background-color: ${j};
    color: ${M};
  }

  :host([color='informative']) {
    background-color: ${Na};
    color: ${q};
  }

  :host([color='severe']) {
    background-color: ${Ga};
    color: ${gt};
  }

  :host([color='subtle']) {
    background-color: ${M};
    color: ${j};
  }

  :host([color='success']) {
    background-color: ${_a};
    color: ${gt};
  }

  :host([color='warning']) {
    background-color: ${Ka};
    color: ${Ba};
  }
`,Gr=v.partial`
  :host([appearance='ghost']) {
    color: ${Ho};
    background-color: initial;
  }

  :host([appearance='ghost'][color='danger']) {
    color: ${Kn};
  }

  :host([appearance='ghost'][color='important']) {
    color: ${j};
  }

  :host([appearance='ghost'][color='informative']) {
    color: ${q};
  }

  :host([appearance='ghost'][color='severe']) {
    color: ${Jn};
  }

  :host([appearance='ghost'][color='subtle']) {
    color: ${We};
  }

  :host([appearance='ghost'][color='success']) {
    color: ${Ua};
  }

  :host([appearance='ghost'][color='warning']) {
    color: ${Dr};
  }
`,Al=v.partial`
  :host([appearance='outline']) {
    border-color: currentColor;
    color: ${Ho};
    background-color: initial;
  }

  :host([appearance='outline'][color='danger']) {
    color: ${Kn};
  }

  :host([appearance='outline'][color='important']) {
    color: ${q};
    border-color: ${Ne};
  }

  :host([appearance='outline'][color='informative']) {
    color: ${q};
    border-color: ${ao};
  }

  :host([appearance='outline'][color='severe']) {
    color: ${Jn};
  }

  :host([appearance='outline'][color='subtle']) {
    color: ${kr};
  }

  :host([appearance='outline'][color='success']) {
    color: ${qa};
  }

  :host([appearance='outline'][color='warning']) {
    color: ${Dr};
  }
`,Tl=v.partial`
  :host([appearance='tint']) {
    background-color: ${Ia};
    color: ${wa};
    border-color: ${Fr};
  }

  :host([appearance='tint'][color='danger']) {
    background-color: ${Tr};
    color: ${zr};
    border-color: ${Ir};
  }

  :host([appearance='tint'][color='important']) {
    background-color: ${q};
    color: ${M};
    border-color: ${G};
  }

  :host([appearance='tint'][color='informative']) {
    background-color: ${Pa};
    color: ${q};
    border-color: ${ao};
  }

  :host([appearance='tint'][color='severe']) {
    background-color: ${Or};
    color: ${Xa};
    border-color: ${Hr};
  }

  :host([appearance='tint'][color='subtle']) {
    background-color: ${M};
    color: ${q};
    border-color: ${ao};
  }

  :host([appearance='tint'][color='success']) {
    background-color: ${Er};
    color: ${Wa};
    border-color: ${ja};
  }

  :host([appearance='tint'][color='warning']) {
    background-color: ${Ya};
    color: ${Dr};
    border-color: ${Ja};
  }
`;var Il=v`
  :host([shape='square']) {
    border-radius: ${lo};
  }

  :host([shape='rounded']) {
    border-radius: ${z};
  }

  :host([shape='rounded']:is([size='tiny'], [size='extra-small'], [size='small'])) {
    border-radius: ${Ce};
  }

  ${Tl}
  ${Al}
  ${Gr}
  ${Ur}
  ${qr}
  ${Wr}

  @media (forced-colors: active) {
    :host,
    :host([appearance='outline']),
    :host([appearance='tint']) {
      border-color: CanvasText;
    }
  }
`;function He(t){return t?typeof t=="string"?new Ke(t):"inline"in t?t.inline():t:Ke.empty}var qe=class{};function dt(t){return $` <slot name="end" ${K("end")}>${He(t.end)}</slot> `.inline()}function Ue(t){return $` <slot name="start" ${K("start")}>${He(t.start)}</slot> `.inline()}function up(t={}){return $`
    ${Ue(t)}
    <slot>${He(t.defaultContent)}</slot>
    ${dt(t)}
  `}var zl=up();var El={name:Cl,registry:m.registry,styles:Il,template:zl};function ut(t,...e){let o=eo.locate(t);e.forEach(r=>{Object.getOwnPropertyNames(r.prototype).forEach(i=>{i!=="constructor"&&Object.defineProperty(t.prototype,i,Object.getOwnPropertyDescriptor(r.prototype,i))}),eo.locate(r).forEach(i=>o.push(i))})}var Wo=class extends C{};ut(Wo,qe);Wo.define(El);var qo={submit:"submit",reset:"reset",button:"button"};var Ol=`${m.prefix}-button`;var pp=v`
  ${I("inline-flex")}

  :host {
    --icon-spacing: ${ge};
    position: relative;
    contain: layout style;
    vertical-align: middle;
    align-items: center;
    box-sizing: border-box;
    justify-content: center;
    text-align: center;
    text-decoration-line: none;
    margin: 0;
    min-height: 32px;
    outline-style: none;
    background-color: ${M};
    color: ${j};
    border: ${O} solid ${Re};
    padding: 0 ${se};
    min-width: 96px;
    border-radius: ${z};
    font-size: ${oe};
    font-family: ${F};
    font-weight: ${ee};
    line-height: ${re};
    transition-duration: ${Vo};
    transition-property: background, border, color;
    transition-timing-function: ${At};
    cursor: pointer;
    user-select: none;
  }

  .content {
    display: inherit;
  }

  :host(:hover) {
    background-color: ${Sr};
    color: ${vr};
    border-color: ${et};
  }

  :host(:hover:active) {
    background-color: ${$r};
    border-color: ${Nt};
    color: ${va};
    outline-style: none;
  }

  :host(:focus-visible) {
    border-color: ${G};
    outline: ${ne} solid ${G};
    box-shadow: ${ho}, 0 0 0 2px ${Fe};
  }

  @media screen and (prefers-reduced-motion: reduce) {
    :host {
      transition-duration: 0.01ms;
    }
  }

  ::slotted(svg) {
    font-size: 20px;
    height: 20px;
    width: 20px;
    fill: currentColor;
  }

  ::slotted([slot='start']) {
    margin-inline-end: var(--icon-spacing);
  }

  ::slotted([slot='end']),
  [slot='end'] {
    flex-shrink: 0;
    margin-inline-start: var(--icon-spacing);
  }

  :host([icon-only]) {
    min-width: 32px;
    max-width: 32px;
  }

  :host([size='small']) {
    --icon-spacing: ${pe};
    min-height: 24px;
    min-width: 64px;
    padding: 0 ${lt};
    border-radius: ${Ce};
    font-size: ${X};
    line-height: ${Z};
    font-weight: ${Q};
  }

  :host([size='small'][icon-only]) {
    min-width: 24px;
    max-width: 24px;
  }

  :host([size='large']) {
    min-height: 40px;
    border-radius: ${Mr};
    padding: 0 ${ml};
    font-size: ${fe};
    line-height: ${Se};
  }

  :host([size='large'][icon-only]) {
    min-width: 40px;
    max-width: 40px;
  }

  :host([size='large']) ::slotted(svg) {
    font-size: 24px;
    height: 24px;
    width: 24px;
  }

  :host(:is([shape='circular'], [shape='circular']:focus-visible)) {
    border-radius: ${he};
  }

  :host(:is([shape='square'], [shape='square']:focus-visible)) {
    border-radius: ${lo};
  }

  :host([appearance='primary']) {
    background-color: ${Pr};
    color: ${gt};
    border-color: transparent;
  }

  :host([appearance='primary']:hover) {
    background-color: ${Aa};
  }

  :host([appearance='primary']:is(:hover, :hover:active):not(:focus-visible)) {
    border-color: transparent;
  }

  :host([appearance='primary']:is(:hover, :hover:active)) {
    color: ${gt};
  }

  :host([appearance='primary']:hover:active) {
    background-color: ${Ta};
  }

  :host([appearance='primary']:focus-visible) {
    border-color: ${gt};
    box-shadow: ${po}, 0 0 0 2px ${Fe};
  }

  :host([appearance='outline']) {
    background-color: ${xe};
  }

  :host([appearance='outline']:hover) {
    background-color: ${Un};
  }

  :host([appearance='outline']:hover:active) {
    background-color: ${Gn};
  }

  :host([appearance='subtle']) {
    background-color: ${Ca};
    color: ${Je};
    border-color: transparent;
  }

  :host([appearance='subtle']:hover) {
    background-color: ${Br};
    color: ${yr};
    border-color: transparent;
  }

  :host([appearance='subtle']:hover:active) {
    background-color: ${Do};
    color: ${xr};
    border-color: transparent;
  }

  :host([appearance='subtle']:hover) ::slotted(svg) {
    fill: ${Wn};
  }

  :host([appearance='subtle']:hover:active) ::slotted(svg) {
    fill: ${qn};
  }

  :host([appearance='transparent']) {
    background-color: ${xe};
    color: ${Je};
  }

  :host([appearance='transparent']:hover) {
    background-color: ${Un};
    color: ${Wn};
  }

  :host([appearance='transparent']:hover:active) {
    background-color: ${Gn};
    color: ${qn};
  }

  :host(:is([appearance='transparent'], [appearance='transparent']:is(:hover, :active))) {
    border-color: transparent;
  }
`,Hl=v`
  ${pp}

  :host(:is(:disabled, [disabled], [disabled-focusable], [appearance]:disabled, [appearance][disabled], [appearance][disabled-focusable])),
  :host(:is(:disabled, [disabled], [disabled-focusable], [appearance]:disabled, [appearance][disabled], [appearance][disabled-focusable]):hover),
  :host(:is(:disabled, [disabled], [disabled-focusable], [appearance]:disabled, [appearance][disabled], [appearance][disabled-focusable]):hover:active) {
    background-color: ${st};
    border-color: ${ue};
    color: ${U};
    cursor: not-allowed;
  }

  :host([appearance='primary']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='primary']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    border-color: transparent;
  }

  :host([appearance='outline']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='outline']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    background-color: ${xe};
  }

  :host([appearance='subtle']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='subtle']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    background-color: ${xe};
    border-color: transparent;
  }

  :host([appearance='transparent']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='transparent']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    border-color: transparent;
    background-color: ${xe};
  }

  @media (forced-colors: active) {
    :host {
      background-color: ButtonFace;
      color: ButtonText;
    }

    :host(:is(:hover, :focus-visible)) {
      border-color: Highlight !important;
    }

    :host([appearance='primary']:not(:is(:hover, :focus-visible))) {
      background-color: Highlight;
      color: HighlightText;
      forced-color-adjust: none;
    }

    :host(
        :is(
            :disabled,
            [disabled],
            [disabled-focusable],
            [appearance]:disabled,
            [appearance][disabled],
            [appearance][disabled-focusable]
          )
      ) {
      background-color: ButtonFace;
      color: GrayText;
      border-color: ButtonText;
    }
  }
`;function hp(t={}){return $`
    <template
      @click="${(e,o)=>e.clickHandler(o.event)}"
      @keypress="${(e,o)=>e.keypressHandler(o.event)}"
    >
      ${Ue(t)}
      <span class="content" part="content">
        <slot ${ce("defaultSlottedContent")}></slot>
      </span>
      ${dt(t)}
    </template>
  `}var Dl=hp();var Ml={name:Ol,registry:m.registry,styles:Hl,template:Dl};function Ge(t){let e=t.ownerDocument;t?.isConnected&&t?.hasAttribute("autofocus")&&t?.checkVisibility?.({contentVisibilityAuto:!0,visibilityProperty:!0})&&[null,t,e.body,e.documentElement].includes(e.activeElement)&&L.enqueue(()=>{t.focus()})}var $e=class extends C{disabledChanged(){this.setTabIndex()}disabledFocusableChanged(e,o){this.elementInternals&&(this.elementInternals.ariaDisabled=`${!!o}`)}get form(){return this.elementInternals.form}static{this.formAssociated=!0}get labels(){return Object.freeze(Array.from(this.elementInternals.labels))}typeChanged(e,o){o!==qo.submit&&(this.formSubmissionFallbackControl?.remove(),this.shadowRoot?.querySelector('slot[name="internal"]')?.remove())}clickHandler(e){if(e&&this.disabledFocusable){e.stopImmediatePropagation();return}return this.press(),!0}connectedCallback(){super.connectedCallback(),this.elementInternals.ariaDisabled=`${!!this.disabledFocusable}`,this.setTabIndex(),Ge(this)}constructor(){super(),this.disabledFocusable=!1,this.elementInternals=this.attachInternals(),this.elementInternals.role="button"}createAndInsertFormSubmissionFallbackControl(){let e=this.formSubmissionFallbackControlSlot??document.createElement("slot");e.setAttribute("name","internal"),this.shadowRoot?.appendChild(e),this.formSubmissionFallbackControlSlot=e;let o=this.formSubmissionFallbackControl??document.createElement("button");o.style.display="none",o.setAttribute("type","submit"),o.setAttribute("slot","internal"),this.formNoValidate&&o.toggleAttribute("formnovalidate",!0),this.elementInternals.form?.id&&o.setAttribute("form",this.elementInternals.form.id),this.name&&o.setAttribute("name",this.name),this.value&&o.setAttribute("value",this.value),this.formAction&&o.setAttribute("formaction",this.formAction??""),this.formEnctype&&o.setAttribute("formenctype",this.formEnctype??""),this.formMethod&&o.setAttribute("formmethod",this.formMethod??""),this.formTarget&&o.setAttribute("formtarget",this.formTarget??""),this.append(o),this.formSubmissionFallbackControl=o}formDisabledCallback(e){this.disabled=e}keypressHandler(e){if(e&&this.disabledFocusable){e.stopImmediatePropagation();return}if(e.key==="Enter"||e.key===" "){this.click();return}return!0}press(){switch(this.type){case qo.reset:{this.resetForm();break}case qo.submit:{this.submitForm();break}}}resetForm(){this.elementInternals.form?.reset()}setTabIndex(){if(this.disabled){this.removeAttribute("tabindex");return}this.tabIndex=Number(this.getAttribute("tabindex")??0)<0?-1:0}submitForm(){if(!(!this.elementInternals.form||this.disabled||this.type!==qo.submit)){if(!this.name&&!this.formAction&&!this.formEnctype&&!this.formAttribute&&!this.formMethod&&!this.formNoValidate&&!this.formTarget){this.elementInternals.form.requestSubmit();return}try{this.elementInternals.setFormValue(this.value??""),this.elementInternals.form.requestSubmit(this)}catch{this.createAndInsertFormSubmissionFallbackControl(),this.elementInternals.setFormValue(null),this.elementInternals.form.requestSubmit(this.formSubmissionFallbackControl)}}}};l([B],$e.prototype,"defaultSlottedContent",void 0);l([p({mode:"boolean"})],$e.prototype,"disabled",void 0);l([p({attribute:"disabled-focusable",mode:"boolean"})],$e.prototype,"disabledFocusable",void 0);l([p({attribute:"formaction"})],$e.prototype,"formAction",void 0);l([p({attribute:"form"})],$e.prototype,"formAttribute",void 0);l([p({attribute:"formenctype"})],$e.prototype,"formEnctype",void 0);l([p({attribute:"formmethod"})],$e.prototype,"formMethod",void 0);l([p({attribute:"formnovalidate",mode:"boolean"})],$e.prototype,"formNoValidate",void 0);l([p({attribute:"formtarget"})],$e.prototype,"formTarget",void 0);l([p],$e.prototype,"name",void 0);l([p],$e.prototype,"type",void 0);l([p],$e.prototype,"value",void 0);var Uo=class extends $e{};ut(Uo,qe);Uo.define(Ml);var Rl=`${m.prefix}-checkbox`;var mo=CSS.supports("anchor-name: --a"),Ll="anchor"in HTMLElement.prototype,ei=CSS.supports("selector(:state(g))");var _l=new Map;function R(t){return _l.get(t)??_l.set(t,ei?`:state(${t})`:`[state--${t}]`).get(t)}function E(t,e,o){if(!(!e||!t)){if(!ei){t.shadowRoot.host.toggleAttribute(`state--${e}`,o);return}if(o??!t.states.has(e)){t.states.add(e);return}t.states.delete(e)}}var ti=new WeakMap;function fp(t,e){if(!t||!e)return!1;if(ti.has(t))return ti.get(t).has(e);let o=new Set(Object.values(t));return ti.set(t,o),o.has(e)}function Xr(t,e="",o="",r,n=""){E(t,`${n}${e}`,!1),(!r||fp(r,o))&&E(t,`${n}${o}`,!0)}var Ob=R("active"),Vl=R("bad-input"),_=R("checked"),jl=R("custom-error"),Wl=R("description"),ql=R("disabled"),P=":is([disabled], :disabled)",Hb=R("error"),Ul=R("flip-block"),Gl=R("focus-visible"),Db=R("has-message"),It=R("indeterminate"),Gt=R("multiple"),Xl=R("open"),Yl=R("pattern-mismatch"),Kl=R("placeholder-shown"),Mb=R("pressed"),Jl=R("range-overflow"),Ql=R("range-underflow"),Zl=R("required"),Yr=R("selected"),ec=R("step-mismatch"),Rb=R("submenu"),tc=R("too-long"),oc=R("too-short"),rc=R("type-mismatch"),nc=R("user-invalid"),ic=R("valid"),ac=R("value-missing");var sc=v`
  ${I("inline-flex")}

  :host {
    --size: 16px;
    background-color: ${M};
    border-radius: ${Ce};
    border: ${O} solid ${Ne};
    box-sizing: border-box;
    cursor: pointer;
    position: relative;
    width: var(--size);
  }

  :host,
  .indeterminate-indicator,
  .checked-indicator {
    aspect-ratio: 1;
  }

  :host(:hover) {
    border-color: ${Qe};
  }

  :host(:active) {
    border-color: ${Ze};
  }

  :host(${_}:hover) {
    background-color: ${jt};
    border-color: ${Oa};
  }

  :host(${_}:active) {
    background-color: ${Wt};
    border-color: ${Cr};
  }

  :host(:focus-visible) {
    outline: none;
  }

  :host(:not([slot='input']))::after {
    content: '';
    position: absolute;
    inset: -8px;
    box-sizing: border-box;
    outline: none;
    border: ${ne} solid ${G};
    border-radius: ${z};
  }

  :host(:not([slot='input']):focus-visible)::after {
    border-color: ${Fe};
  }

  .indeterminate-indicator,
  .checked-indicator {
    color: ${We};
    inset: 0;
    margin: auto;
    position: absolute;
  }

  ::slotted([slot='checked-indicator']),
  .checked-indicator {
    fill: currentColor;
    display: inline-flex;
    flex: 1 0 auto;
    width: 12px;
  }

  :host(:not(${_})) *:is(::slotted([slot='checked-indicator']), .checked-indicator) {
    display: none;
  }

  :host(${_}),
  :host(${It}) {
    border-color: ${ke};
  }

  :host(${_}),
  :host(${It}) .indeterminate-indicator {
    background-color: ${Vt};
  }

  :host(${It}) .indeterminate-indicator {
    border-radius: ${Ce};
    position: absolute;
    width: calc(var(--size) / 2);
    inset: 0;
  }

  :host([size='large']) {
    --size: 20px;
  }

  :host([size='large']) ::slotted([slot='checked-indicator']),
  :host([size='large']) .checked-indicator {
    width: 16px;
  }

  :host([shape='circular']),
  :host([shape='circular']) .indeterminate-indicator {
    border-radius: ${he};
  }

  :host(${P}),
  :host(${P}${_}) {
    background-color: ${st};
    border-color: ${ue};
  }

  :host(${P}) {
    cursor: unset;
  }

  :host(${P}${It}) .indeterminate-indicator {
    background-color: ${ue};
  }

  :host(${P}${_}) .checked-indicator {
    color: ${ue};
  }

  @media (forced-colors: active) {
    :host {
      border-color: FieldText;
    }

    :host(:not([slot='input']:focus-visible))::after {
      border-color: Canvas;
    }

    :host(:not(${P}):hover),
    :host(${_}:not(${P}):hover),
    :host(:not([slot='input']):focus-visible)::after {
      border-color: Highlight;
    }

    .indeterminate-indicator,
    .checked-indicator {
      color: HighlightText;
    }

    :host(${_}),
    :host(${It}) .indeterminate-indicator {
      background-color: FieldText;
    }

    :host(${_}:not(${P}):hover),
    :host(${It}:not(${P}):hover) .indeterminate-indicator {
      background-color: Highlight;
    }

    :host(${P}) {
      border-color: GrayText;
    }

    :host(${P}${It}) .indeterminate-indicator {
      background-color: GrayText;
    }

    :host(${P}),
    :host(${P}${_}) .checked-indicator {
      color: GrayText;
    }
  }
`;var gp=$.partial(`
    <svg
        fill="currentColor"
        aria-hidden="true"
        class="checked-indicator"
        width="1em"
        height="1em"
        viewBox="0 0 12 12"
        xmlns="http://www.w3.org/2000/svg">
            <path d="M9.76 3.2c.3.29.32.76.04 1.06l-4.25 4.5a.75.75 0 0 1-1.08.02L2.22 6.53a.75.75 0 0 1 1.06-1.06l1.7 1.7L8.7 3.24a.75.75 0 0 1 1.06-.04Z" fill="currentColor"></path>
    </svg>
`),mp=$.partial(`
    <span class="indeterminate-indicator"></span>
`);function bp(t={}){return $`
    <template
      @click="${(e,o)=>e.clickHandler(o.event)}"
      @input="${(e,o)=>e.inputHandler(o.event)}"
      @keydown="${(e,o)=>e.keydownHandler(o.event)}"
      @keyup="${(e,o)=>e.keyupHandler(o.event)}"
    >
      <slot name="checked-indicator">${He(t.checkedIndicator)}</slot>
      <slot name="indeterminate-indicator">${He(t.indeterminateIndicator)}</slot>
    </template>
  `}var lc=bp({checkedIndicator:gp,indeterminateIndicator:mp});var cc={name:Rl,registry:m.registry,styles:sc,template:lc};var Le=class extends C{constructor(){super(...arguments),this.initialValue="on",this._keydownPressed=!1,this.dirtyChecked=!1,this.elementInternals=this.attachInternals(),this._validationFallbackMessage="",this._value=this.initialValue}get checked(){return w.track(this,"checked"),!!this._checked}set checked(e){this._checked=e,this.setFormValue(e?this.value:null),this.setValidity(),this.setAriaChecked(),E(this.elementInternals,"checked",e),w.notify(this,"checked")}disabledChanged(e,o){this.disabled?this.removeAttribute("tabindex"):this.tabIndex=Number(this.getAttribute("tabindex")??0)<0?-1:0,this.elementInternals.ariaDisabled=this.disabled?"true":"false",E(this.elementInternals,"disabled",this.disabled)}disabledAttributeChanged(e,o){this.disabled=!!o}initialCheckedChanged(e,o){this.dirtyChecked||(this.checked=!!o)}initialValueChanged(e,o){this._value=o}requiredChanged(e,o){this.elementInternals&&(this.setValidity(),this.elementInternals.ariaRequired=this.required?"true":"false")}get form(){return this.elementInternals.form}static{this.formAssociated=!0}get labels(){return Object.freeze(Array.from(this.elementInternals.labels))}get validationMessage(){if(this.elementInternals?.validationMessage)return this.elementInternals.validationMessage;if(!this._validationFallbackMessage){let e=document.createElement("input");e.type="checkbox",e.required=!0,e.checked=!1,this._validationFallbackMessage=e.validationMessage}return this._validationFallbackMessage}get validity(){return this.elementInternals.validity}get value(){return w.track(this,"value"),this._value}set value(e){this._value=e,this.elementInternals&&(this.setFormValue(e),this.setValidity()),w.notify(this,"value")}get willValidate(){return this.elementInternals.willValidate}checkValidity(){return this.elementInternals.checkValidity()}clickHandler(e){if(this.disabled)return;this.dirtyChecked=!0;let o=this.checked;return this.toggleChecked(),o!==this.checked&&(this.$emit("change"),this.$emit("input")),!0}connectedCallback(){super.connectedCallback(),this.disabled=!!this.disabledAttribute,this.setAriaChecked(),this.setValidity(),Ge(this)}inputHandler(e){return this.setFormValue(this.value),this.setValidity(),!0}keydownHandler(e){if(e.key!==" ")return!0;this._keydownPressed=!0}keyupHandler(e){if(!this._keydownPressed||e.key!==" ")return!0;this._keydownPressed=!1,this.click()}formResetCallback(){this.checked=this.initialChecked??!1,this.dirtyChecked=!1,this.setValidity()}reportValidity(){return this.elementInternals.reportValidity()}setAriaChecked(e=this.checked){this.elementInternals&&(this.elementInternals.ariaChecked=e?"true":"false")}setFormValue(e,o){this.elementInternals?.setFormValue(e,e??o)}setCustomValidity(e){this.elementInternals.setValidity({customError:!0},e),this.setValidity()}setValidity(e,o,r){if(this.elementInternals){if(this.disabled||!this.required){this.elementInternals.setValidity({});return}this.elementInternals.setValidity({valueMissing:!!this.required&&!this.checked,...e},o??this.validationMessage,r)}}toggleChecked(e=!this.checked){this.checked=e}};l([B],Le.prototype,"disabled",void 0);l([p({attribute:"disabled",mode:"boolean"})],Le.prototype,"disabledAttribute",void 0);l([p({attribute:"form"})],Le.prototype,"formAttribute",void 0);l([p({attribute:"checked",mode:"boolean"})],Le.prototype,"initialChecked",void 0);l([p({attribute:"value",mode:"fromView"})],Le.prototype,"initialValue",void 0);l([p],Le.prototype,"name",void 0);l([p({mode:"boolean"})],Le.prototype,"required",void 0);var Go=class extends Le{indeterminateChanged(e,o){this.setAriaChecked(),E(this.elementInternals,"indeterminate",o)}constructor(){super(),this.elementInternals.role="checkbox"}setAriaChecked(e=this.checked){if(this.indeterminate){this.elementInternals.ariaChecked="mixed";return}super.setAriaChecked(e)}toggleChecked(e=!this.checked){this.indeterminate=!1,super.toggleChecked(e)}};l([B],Go.prototype,"indeterminate",void 0);Go.define(cc);var dc=`${m.prefix}-counter-badge`;var uc=v`
  :host([shape='rounded']) {
    border-radius: ${z};
  }

  :host([shape='rounded']:is([size='tiny'], [size='extra-small'], [size='small'])) {
    border-radius: ${Ce};
  }

  ${qr}
  ${Ur}
  ${Gr}
  ${Wr}

  :host(:is([dot], [dot][appearance][size])) {
    min-width: auto;
    width: 6px;
    height: 6px;
    padding: 0;
  }
`;function vp(t={}){return $`
    ${Ue(t)}
    <span>${e=>e.displayValue}</span>
    ${dt(t)}
  `}var pc=vp();var hc={name:dc,registry:m.registry,styles:uc,template:pc};var vt=class extends C{constructor(){super(...arguments),this.elementInternals=this.attachInternals(),this.count=0,this.overflowCount=99,this.showZero=!1,this.dot=!1}get displayValue(){let e=this.count??0;return!this.showZero&&e===0||this.dot?"":this.overflowCount>0&&e>this.overflowCount?`${this.overflowCount}+`:`${e}`}};l([p({converter:Be})],vt.prototype,"count",void 0);l([p({attribute:"overflow-count",converter:Be})],vt.prototype,"overflowCount",void 0);l([p({attribute:"show-zero",mode:"boolean"})],vt.prototype,"showZero",void 0);l([p({mode:"boolean"})],vt.prototype,"dot",void 0);l([je],vt.prototype,"displayValue",null);var yt=class extends vt{};l([p],yt.prototype,"appearance",void 0);l([p],yt.prototype,"color",void 0);l([p],yt.prototype,"shape",void 0);l([p],yt.prototype,"size",void 0);ut(yt,qe);yt.define(hc);var Kr={horizontal:"horizontal",vertical:"vertical"};var bo={separator:"separator",presentation:"presentation"},oi=Kr;var fc=`${m.prefix}-divider`;var gc=v`
  ${I("flex")}

  :host {
    --_vertical-min-height: 10px;

    contain: content;
  }

  :host::after,
  :host::before {
    align-self: center;
    background: ${ao};
    box-sizing: border-box;
    content: '';
    display: flex;
    flex-grow: 1;
    height: ${O};
  }

  :host([inset]) {
    padding: 0 12px;
  }

  :host ::slotted(*) {
    color: ${Je};
    font-family: ${F};
    font-size: ${X};
    font-weight: ${Q};
    margin: 0;
    padding: 0 12px;
  }

  :host([align-content='start'])::before,
  :host([align-content='end'])::after {
    flex-basis: 12px;
    flex-grow: 0;
    flex-shrink: 0;
  }

  :host([orientation='vertical']) {
    align-items: center;
    flex-direction: column;
    height: 100%;
  }

  :host([orientation='vertical'][inset])::before {
    margin-top: 12px;
  }

  :host([orientation='vertical'][inset])::after {
    margin-bottom: 12px;
  }

  :host([orientation='vertical'])::before,
  :host([orientation='vertical'])::after {
    width: ${O};
    min-height: var(--_vertical-min-height);
    height: 100%;
  }

  /**
   * Use @supports to avoid the scoped styles from applying in Safari. Because
   * Safari supports @scope but ':scope:has(*)' would select a host with no
   * children.
   */
  @supports not selector(:host(:has(*))) {
    @scope {
      :scope:has(*) {
        --_vertical-min-height: 20px;
      }
    }
  }

  :host(:has(*)) {
    --_vertical-min-height: 20px;
  }

  :host([orientation='vertical']) ::slotted(*) {
    display: flex;
    flex-direction: column;
    padding: 12px 0;
    line-height: 20px;
  }

  :host([orientation='vertical'][align-content='start'])::before {
    min-height: 8px;
  }
  :host([orientation='vertical'][align-content='end'])::after {
    min-height: 8px;
  }

  :host([appearance='strong'])::before,
  :host([appearance='strong'])::after {
    background: ${Re};
  }
  :host([appearance='strong']) ::slotted(*) {
    color: ${j};
  }
  :host([appearance='brand'])::before,
  :host([appearance='brand'])::after {
    background: ${Nr};
  }
  :host([appearance='brand']) ::slotted(*) {
    color: ${Ho};
  }
  :host([appearance='subtle'])::before,
  :host([appearance='subtle'])::after {
    background: ${za};
  }
  :host([appearance='subtle']) ::slotted(*) {
    color: ${q};
  }

  @media (forced-colors: active) {
    :host([appearance='strong'])::before,
    :host([appearance='strong'])::after,
    :host([appearance='brand'])::before,
    :host([appearance='brand'])::after,
    :host([appearance='subtle'])::before,
    :host([appearance='subtle'])::after,
    :host::after,
    :host::before {
      background: WindowText;
      color: WindowText;
    }
  }
`;function yp(){return $`<slot></slot>`}var mc=yp();var bc={name:fc,registry:m.registry,styles:gc,template:mc};var vo=class extends C{constructor(){super(...arguments),this.elementInternals=this.attachInternals()}connectedCallback(){super.connectedCallback(),this.elementInternals.role=this.role??bo.separator,this.role!==bo.presentation&&(this.elementInternals.ariaOrientation=this.orientation??oi.horizontal)}roleChanged(e,o){this.$fastController.isConnected&&(this.elementInternals.role=`${o??bo.separator}`),o===bo.presentation&&(this.elementInternals.ariaOrientation=null)}orientationChanged(e,o){this.elementInternals.ariaOrientation=this.role!==bo.presentation?o??null:null,Xr(this.elementInternals,e,o,oi)}};l([p],vo.prototype,"role",void 0);l([p],vo.prototype,"orientation",void 0);var Jr=class extends vo{};Jr.define(bc);var yo={nonModal:"non-modal",modal:"modal",inline:"inline"},vc=`${m.prefix}-drawer`;var yc=v`
  ${I("block")}

  :host {
    --dialog-backdrop: ${Xn};
  }

  :host([type='non-modal']) dialog[open]::backdrop {
    display: none;
  }

  :host([type='non-modal']) dialog {
    position: fixed;
    top: 0;
    bottom: 0;
  }

  :host([type='inline']) {
    height: 100%;
    width: fit-content;
  }

  :host([type='inline']) dialog[open] {
    box-shadow: none;
    position: relative;
  }

  :host([size='small']) dialog {
    width: 320px;
    max-width: 320px;
  }

  :host([size='large']) dialog {
    width: 940px;
    max-width: 940px;
  }

  :host([size='full']) dialog {
    width: 100%;
    max-width: 100%;
  }

  :host([position='end']) dialog {
    margin-inline-start: auto;
    margin-inline-end: 0;
  }

  dialog {
    background: ${M};
    border-radius: 0;
    border: ${O} solid ${G};
    border-inline-end-color: ${G};
    border-inline-start-color: var(--drawer-separator, ${G});
    box-shadow: ${gl};
    box-sizing: border-box;
    color: ${j};
    font-family: ${F};
    font-size: ${oe};
    font-weight: ${Q};
    height: 100%;
    line-height: ${re};
    margin-inline-end: auto;
    margin-inline-start: 0;
    max-height: 100vh;
    max-width: calc(100vw - ${vl});
    outline: none;
    padding: 0;
    bottom: 0;
    top: 0;
    width: var(--drawer-width, 592px);
    z-index: var(--drawer-elevation, 1000);
  }

  dialog::backdrop {
    background: var(--dialog-backdrop);
  }

  @layer animations {
    /* Disable animations for reduced motion */
    @media (prefers-reduced-motion: no-preference) {
      dialog {
        transition: display allow-discrete, opacity, overlay allow-discrete, transform;
        transition-duration: ${Qn};
        transition-timing-function: ${rt};
      }

      /* Exit styles for dialog */
      :host dialog:not([open]) {
        transform: translateX(-100%);
        transition-timing-function: ${ot};
      }
      :host([position='end']) dialog:not([open]) {
        transform: translateX(100%);
        transition-timing-function: ${ot};
      }

      dialog[open] {
        transform: translateX(0);
      }

      dialog::backdrop {
        transition: display allow-discrete, opacity, overlay allow-discrete, scale;
        transition-duration: ${Qn};
        transition-timing-function: ${rt};
        background: var(--dialog-backdrop, ${Xn});
        opacity: 0;
      }

      dialog[open]::backdrop {
        opacity: 1;
      }

      dialog::backdrop {
        transition-timing-function: ${Vr};
      }
    }

    @starting-style {
      dialog[open] {
        transform: translateX(-100%);
      }
      :host([position='end']) dialog[open] {
        transform: translateX(100%);
      }
      dialog[open]::backdrop {
        opacity: 0;
      }
    }
  }
`;function xp(){return $`
    <dialog
      class="dialog"
      part="dialog"
      aria-describedby="${t=>t.dialogDescribedby}"
      aria-labelledby="${t=>t.dialogLabelledby}"
      aria-label="${t=>t.dialogLabel}"
      aria-modal="${t=>t.dialogModal}"
      role="${t=>t.dialogRole}"
      @click="${(t,e)=>t.clickHandler(e.event)}"
      @cancel="${t=>t.cancelHandler()}"
      ${K("dialog")}
    >
      <slot></slot>
    </dialog>
  `}var xc=xp();var kc={name:vc,registry:m.registry,styles:yc,template:xc};var De=class extends C{constructor(){super(...arguments),this.emitToggle=()=>{this.$emit("toggle",{oldState:this.dialog.open?"closed":"open",newState:this.dialog.open?"open":"closed"})},this.emitBeforeToggle=()=>{this.$emit("beforetoggle",{oldState:this.dialog.open?"open":"closed",newState:this.dialog.open?"closed":"open"})}}get dialogDescribedby(){if(this.dialog)return this.ariaDescribedby}get dialogLabel(){if(this.dialog)return this.ariaLabel}get dialogLabelledby(){if(this.dialog)return this.ariaLabelledby}get dialogModal(){if(this.dialog&&this.type===yo.modal)return!0}get dialogRole(){return this.dialog&&this.type===yo.modal?"dialog":this.role}connectedCallback(){super.connectedCallback(),L.enqueue(()=>{this.type=this.type??yo.modal})}show(){L.enqueue(()=>{this.emitBeforeToggle(),this.type===yo.inline||this.type===yo.nonModal?this.dialog.show():this.dialog.showModal(),this.querySelector("[autofocus]")?.focus?.(),this.emitToggle()})}hide(){this.emitBeforeToggle(),this.dialog.close(),this.emitToggle()}clickHandler(e){return this.dialog.open&&e.target===this.dialog&&this.hide(),!0}cancelHandler(){this.hide()}};l([p],De.prototype,"type",void 0);l([p({attribute:"aria-labelledby"})],De.prototype,"ariaLabelledby",void 0);l([p({attribute:"aria-describedby"})],De.prototype,"ariaDescribedby",void 0);l([B],De.prototype,"role",void 0);l([B],De.prototype,"dialog",void 0);l([je],De.prototype,"dialogDescribedby",null);l([je],De.prototype,"dialogLabel",null);l([je],De.prototype,"dialogLabelledby",null);l([je],De.prototype,"dialogModal",null);l([je],De.prototype,"dialogRole",null);De.define(kc);var Sc=`${m.prefix}-drawer-body`;var Qr=v.partial`
  font-family: ${F};
  font-size: ${oe};
  line-height: ${re};
  font-weight: ${Q};
`,Ay=v.partial`
  font-family: ${F};
  font-size: ${oe};
  line-height: ${re};
  font-weight: ${ee};
`,Ty=v.partial`
  font-family: ${F};
  font-size: ${oe};
  line-height: ${re};
  font-weight: ${Rr};
`,$c=v.partial`
  font-family: ${F};
  font-size: ${fe};
  line-height: ${Se};
  font-weight: ${Q};
`,Zr=v.partial`
  font-family: ${F};
  font-size: ${X};
  line-height: ${Z};
  font-weight: ${Q};
`,Iy=v.partial`
  font-family: ${F};
  font-size: ${X};
  line-height: ${Z};
  font-weight: ${ee};
`,zy=v.partial`
  font-family: ${F};
  font-size: ${X};
  line-height: ${Z};
  font-weight: ${Rr};
`,Ey=v.partial`
  font-family: ${F};
  font-size: ${qt};
  line-height: ${Ro};
  font-weight: ${Q};
`,Oy=v.partial`
  font-family: ${F};
  font-size: ${qt};
  line-height: ${Ro};
  font-weight: ${ee};
`,wc=v.partial`
  font-family: ${F};
  font-size: ${co};
  line-height: ${sl};
  font-weight: ${ee};
`,Hy=v.partial`
  font-family: ${F};
  font-size: ${fe};
  line-height: ${Se};
  font-weight: ${ee};
`,Dy=v.partial`
  font-family: ${F};
  font-size: ${fe};
  line-height: ${Se};
  font-weight: ${Rr};
`,My=v.partial`
  font-family: ${F};
  font-size: ${nl};
  line-height: ${dl};
  font-weight: ${ee};
`,Ry=v.partial`
  font-family: ${F};
  font-size: ${rl};
  line-height: ${cl};
  font-weight: ${ee};
`,Ly=v.partial`
  font-family: ${F};
  font-size: ${uo};
  line-height: ${ll};
  font-weight: ${ee};
`,_y=v.partial`
  font-family: ${F};
  font-size: ${il};
  line-height: ${ul};
  font-weight: ${ee};
`,Vy=v.partial`
  font-family: ${F};
  font-size: ${al};
  line-height: ${pl};
  font-weight: ${ee};
`;var Bc=v`
  ${I("grid")}
  :host {
    box-sizing: border-box;
    grid-template-rows: min-content auto min-content;
    position: relative;
    height: 100%;
    padding: ${bl};
    max-height: 100svh;
  }
  .header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    ${wc}
  }

  .footer {
    display: flex;
    justify-content: flex-start;
    gap: ${se};
  }

  ::slotted([slot='title']) {
    font: inherit;
    padding: 0;
    margin: 0;
  }
`;function kp(){return $`
    <div class="header" part="header">
      <slot name="title"></slot>
      <slot name="close" @click="${(t,e)=>t.clickHandler(e.event)}"></slot>
    </div>
    <div class="content" part="content">
      <slot></slot>
    </div>
    <div class="footer" part="footer">
      <slot name="footer"></slot>
    </div>
  `}var Pc=kp();var Nc={name:Sc,registry:m.registry,styles:Bc,template:Pc};function Fc(t,e="-dialog"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var rx=`${m.prefix}-dialog`;var en=class extends C{clickHandler(e){if(!e.defaultPrevented){let o=this.parentElement;Fc(o,"-drawer")&&o.hide()}return!0}};en.define(Nc);var tn={combobox:"combobox",dropdown:"dropdown",select:"select"},Cc=`${m.prefix}-dropdown`;var Ac=v`
  ${I("inline-flex")}

  :host {
    --_indicator-size: 20px;
    --_placeholder-color: ${io};
    --_initial-display: attr(initial-display raw-string, attr(placeholder raw-string, none));

    box-sizing: border-box;
    color: ${j};
    cursor: pointer;
  }

  :host(${Kl}) {
    color: var(--_placeholder-color);
  }

  .control {
    --control-border-color: ${Re};
    appearance: none;
    background-color: ${M};
    border-radius: ${z};
    border: ${O} solid ${G};
    box-shadow: inset 0 0 0 ${O} var(--control-border-color);
    box-sizing: border-box;
    color: inherit;
    column-gap: ${ie};
    display: inline-grid;
    grid-template-columns: 1fr var(--_indicator-size);
    justify-content: space-between;
    min-width: 160px;
    overflow: hidden;
    padding: ${Ft} ${Te};
    white-space: normal;
    position: relative;
    text-align: start;
    width: 100%;
    z-index: 1;
    ${Qr}
  }

  :host([size='small']) .control {
    column-gap: ${ie};
    padding: ${ct} ${ge};
    ${Zr}
  }

  :host([size='large']) .control {
    column-gap: ${lt};
    padding: ${tt} ${se};
    ${$c}
  }

  /* webkit, firefox */
  :host(:not(:has([slot='control']))) slot[name='control']::before {
    content: var(--_initial-display);
  }
  /* chromium */
  @scope {
    :scope:not(:has([slot='control'])) slot[name='control']::before {
      content: var(--_initial-display);
    }
  }

  :host(:is(:not([value]), [value=''])) slot[name='control']::before {
    color: var(--_placeholder-color);
  }

  ::slotted(:is(input, button)) {
    all: unset;
  }

  slot[name='control']::before,
  ::slotted(:is(input, button)) {
    grid-area: 1 / 1;
  }

  ::slotted(button) {
    cursor: pointer;
  }

  ::slotted(input) {
    cursor: text;
    min-width: 0;
    width: 100%;
  }

  ::slotted(input)::placeholder {
    color: var(--_placeholder-color);
  }

  :where(slot[name='indicator'] > *, ::slotted([slot='indicator'])) {
    all: unset;
    align-items: center;
    appearance: none;
    aspect-ratio: 1;
    color: ${q};
    display: inline-flex;
    grid-area: 1 / 2;
    justify-content: center;
    width: var(--_indicator-size);
  }

  :host([size='small']) :where(slot[name='indicator'] > *, ::slotted([slot='indicator'])) {
    --_indicator-size: 16px;
  }

  :host([size='large']) :where(slot[name='indicator'] > *, ::slotted([slot='indicator'])) {
    --_indicator-size: 24px;
  }

  .control::after,
  .control::before {
    content: '' / '';
    inset: auto 0 0;
    pointer-events: none;
    position: absolute;
  }

  .control::before {
    background-color: ${Ne};
    height: ${O};
  }

  .control::after {
    background-color: ${ke};
    height: ${ne};
    scale: 0 1;
    transition: scale ${go} ${rt};
  }

  /**
  * focus-ring style uses lingering :focus-within selector due to platform limitations
  * TODO: Convert selector to \`:host(:has(:focus-visible)) .control\` when browser support increases
  * ISSUE: https://issues.chromium.org/issues/40062355
  */
  :host(:where(:focus-within)) .control {
    border-radius: ${z};
    box-shadow: inset 0 0 0 1px ${Ar};
    outline: ${ne} solid ${Fe};
  }

  :host(:where(${Xl}, :focus-within)) .control::after {
    scale: 1 1;
    transition-duration: ${Ct};
    transition-timing-function: ${ot};
  }

  :host([appearance='transparent']) .control {
    --control-border-color: ${so};
    background-color: ${xe};
    border-radius: ${lo};
  }

  .control:hover {
    --control-border-color: ${et};
  }

  .control:hover::before {
    background-color: ${Qe};
  }

  .control:hover::after {
    background-color: ${jt};
  }

  .control:active {
    --control-border-color: ${Nt};
  }

  .control:active::before {
    background-color: ${Ze};
  }

  .control:active::after {
    background-color: ${Wt};
  }

  :host([appearance='transparent']) .control:is(:hover, :active) {
    --control-border-color: ${so};
  }

  :host([appearance='transparent']) .control:hover::after {
    background-color: ${ke};
  }

  :host([appearance='filled-darker']) .control {
    background-color: ${mt};
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control {
    --control-border-color: ${G};
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control:is(:hover, :active) {
    --control-border-color: ${G};
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control::before {
    background-color: initial;
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control:is(:hover, :active)::after {
    background-color: ${ke};
  }

  :host(${P}),
  :host(${P}) ::slotted(:where(button, input)) {
    cursor: not-allowed;
  }

  :host(${P}) .control::before,
  :host(${P}) .control::after {
    content: none;
  }

  :host(${P}) .control:is(*, :active, :hover),
  :host(${P}) :where(slot[name='indicator'] > *, ::slotted([slot='indicator'])) {
    --control-border-color: ${ue};
    background-color: ${st};
    color: ${U};
  }

  ::slotted(:not([slot]):not([popover])),
  ::slotted([popover]:not(:popover-open)) {
    display: none;
  }

  @supports not (anchor-name: --anchor) {
    :host {
      --listbox-max-height: 50vh;
      --margin-offset: calc(${re} + (${Ft} * 2) + ${O});
    }

    :host([size='small']) {
      --margin-offset: calc(${Z} + (${ct} * 2) + ${O});
    }

    :host([size='large']) {
      --margin-offset: calc(${Se} + (${tt} * 2) + ${O});
    }
  }

  @media (forced-colors: active) {
    :host(${P}) .control {
      border-color: GrayText;
    }
    :host(${P}) :where(slot[name='indicator'] > *, ::slotted([slot='indicator'])) {
      color: GrayText;
    }
  }
`;var Sp=$`
  <svg class="chevron-down-20-regular" aria-hidden="true" slot="indicator" viewBox="0 0 20 20" ${K("indicator")}>
    <path
      d="M15.85 7.65a.5.5 0 0 1 0 .7l-5.46 5.49a.55.55 0 0 1-.78 0L4.15 8.35a.5.5 0 1 1 .7-.7L10 12.8l5.15-5.16a.5.5 0 0 1 .7 0"
      fill="currentColor"
    />
  </svg>
`,Tc=$`
  <input
    @input="${(t,e)=>t.inputHandler(e.event)}"
    @change="${(t,e)=>t.changeHandler(e.event)}"
    aria-activedescendant="${t=>t.activeDescendant}"
    aria-controls="${t=>t.listbox?.id??null}"
    aria-labelledby="${t=>t.ariaLabelledBy}"
    aria-expanded="${t=>t.open}"
    aria-haspopup="listbox"
    size="1"
    placeholder="${t=>t.placeholder}"
    role="combobox"
    ?disabled="${t=>t.disabled}"
    value="${t=>t.initialValue}"
    slot="control"
    ${K("control")}
  />
`,Ic=$`
  <button
    aria-activedescendant="${t=>t.activeDescendant}"
    aria-controls="${t=>t.listbox?.id??null}"
    aria-expanded="${t=>t.open}"
    aria-haspopup="listbox"
    role="combobox"
    ?disabled="${t=>t.disabled}"
    type="button"
    slot="control"
    ${K("control")}
  >
    ${t=>t.displayValue}
  </button>
`;function $p(t={}){return $`
    <template
      @click="${(e,o)=>e.clickHandler(o.event)}"
      @focusout="${(e,o)=>e.focusoutHandler(o.event)}"
      @keydown="${(e,o)=>e.keydownHandler(o.event)}"
      @mousedown="${(e,o)=>e.mousedownHandler(o.event)}"
    >
      <div class="control">
        <slot name="control" ${K("controlSlot")}></slot>
        <slot name="indicator" ${K("indicatorSlot")}>${He(t.indicator)}</slot>
      </div>
      <slot @slotchange="${(e,o)=>e.slotchangeHandler(o.event)}"></slot>
    </template>
  `}var zc=$p({indicator:Sp});var Ec={name:Cc,registry:m.registry,styles:Ac,template:zc};function ri(t,e="-listbox"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var Oc=`${m.prefix}-listbox`;function xt(t,e="-option"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var Hc=`${m.prefix}-option`;var Dc={ltr:"ltr",rtl:"rtl"},Mc=t=>t.closest("[dir]")?.dir==="rtl"?Dc.rtl:Dc.ltr;function ni(t){return t.closest("[lang]")?.lang??"en"}function Rc(t,e){if("requestIdleCallback"in globalThis)return globalThis.requestIdleCallback(t,e);let o=Date.now();return setTimeout(()=>{t({didTimeout:e?.timeout?Date.now()-o>=e.timeout:!1,timeRemaining:()=>0})},e?.timeout??1)}function Xt(t,e,o){let r=o?.shallow??!1,n=o?.timeout??50,i=o?.idleCallback??!1,a=`${r?":scope > ":""}:not(:defined)`,s=u=>{if(t.querySelector(a)===null||u&&u.timeRemaining()<=0){i?Rc(e,{timeout:n}):e();return}Rc(s,{timeout:n})};s()}var wp=0;function Ie(t="id-"){let e=`${t}${wp++}`;return document.getElementById(e)?Ie(t):e}var ae=class t extends C{static{this.elementIdentity="dropdown"}get activeDescendant(){if(this.open)return this.enabledOptions[this.activeIndex]?.id}activeIndexChanged(e,o){if(typeof o=="number"){let r=this.matches(":has(:focus-visible)")?o:-1;this.enabledOptions.forEach((n,i)=>{n.toggleAttribute("active",i===r)}),this.open&&this.enabledOptions[r]?.scrollIntoView({block:"nearest"})}}controlChanged(e,o){o&&(o.id=o.id||Ie("input-"))}disabledChanged(e,o){this.listbox&&L.enqueue(()=>{this.options.forEach(r=>{r.disabled=r.disabledAttribute||this.disabled})})}get displayValue(){if(!this.$fastController.isConnected||!this.control||this.isCombobox&&this.multiple)return E(this.elementInternals,"placeholder-shown",!1),"";this.listFormatter=this.listFormatter??new Intl.ListFormat(ni(this),{type:"conjunction",style:"narrow"});let e=this.listFormatter.format(this.selectedOptions.map(o=>o.text));return E(this.elementInternals,"placeholder-shown",!e),this.isCombobox?e:e||this.placeholder}listboxChanged(e,o){if(e&&w.getNotifier(this).unsubscribe(e),o){o.dropdown=this,o.popover="manual",o.tabIndex=-1;let r=w.getNotifier(this);if(r.subscribe(o),r.notify("multiple"),L.enqueue(()=>{this.options.forEach(n=>{n.disabled=n.disabledAttribute||this.disabled,n.name=this.name}),this.enabledOptions.filter(n=>n.defaultSelected).forEach((n,i)=>{n.selected=this.multiple||i===0}),this.setValidity()}),mo){let n=this.style.getPropertyValue("anchor-name")||Ie("--dropdown-anchor-");this.style.setProperty("anchor-name",n),this.listbox.style.setProperty("position-anchor",n)}}}multipleChanged(e,o){this.elementInternals.ariaMultiSelectable=o?"true":"false",E(this.elementInternals,"multiple",o),this.value=null}nameChanged(e,o){this.listbox&&L.enqueue(()=>{this.options.forEach(r=>{r.name=o})})}openChanged(e,o){E(this.elementInternals,"open",o),this.elementInternals.ariaExpanded=o?"true":"false",this.activeIndex=this.selectedIndex??-1,mo||this.anchorPositionFallback(o)}typeChanged(e,o){this.$fastController.isConnected&&this.insertControl()}get enabledOptions(){return this.listbox?.enabledOptions??Array.from(this.querySelectorAll("*")).filter(e=>xt(e)&&!e.disabled)}static{this.formAssociated=!0}get freeformOption(){return this.enabledOptions.find(e=>e.freeform)}get isCombobox(){return this.type===tn.combobox}get labels(){return Object.freeze(Array.from(this.elementInternals.labels))}get options(){return this.listbox?.options??Array.from(this.querySelectorAll("*")).filter(e=>xt(e))}get selectedIndex(){return this.enabledOptions.findIndex(e=>e.selected)??-1}get selectedOptions(){return this.listbox?.selectedOptions??[]}get validationMessage(){if(this.elementInternals.validationMessage)return this.elementInternals.validationMessage;if(!this._validationFallbackMessage){let e=document.createElement("input");e.type="radio",e.name="validation-message-fallback",e.required=!0,e.checked=!1,this._validationFallbackMessage=e.validationMessage}return!this.disabled&&this.required&&this.listbox.selectedOptions.length===0?this._validationFallbackMessage:""}get validity(){return this.elementInternals.validity}get value(){return w.notify(this,"value"),this.enabledOptions.find(e=>e.selected)?.value??null}set value(e){this.multiple||(this.selectOption(this.enabledOptions.findIndex(o=>o.value===e)),w.track(this,"value"))}get willValidate(){return this.elementInternals.willValidate}changeHandler(e){if(this===e.target)return!0;let o=this.isCombobox?this.enabledOptions.findIndex(r=>r.text===this.control.value):this.enabledOptions.indexOf(e.target);return this.selectOption(o,!0),!0}checkValidity(){return this.elementInternals.checkValidity()}clickHandler(e){if(this.disabled)return;let o=e.target;if(this.focus(),(o===this.control||e.composedPath().includes(this.indicator))&&!this.isCombobox)return this.listbox.togglePopover(),!0;if(!this.open)return this.listbox.showPopover(),!0;if(xt(o)){if(o.disabled)return;this.selectOption(this.enabledOptions.indexOf(o),!0),this.multiple||(this.isCombobox&&(this.control.value=o.text,this.updateFreeformOption()),this.listbox.hidePopover())}return!0}constructor(){super(),this.activeIndex=0,this.id=Ie("dropdown-"),this.required=!1,this.type=tn.dropdown,this.repositionListbox=()=>{this.frameId&&cancelAnimationFrame(this.frameId),this.frameId=requestAnimationFrame(()=>{let e=this.getBoundingClientRect(),o=window.innerWidth-e.right,r=e.left;this.listbox.style.minWidth=`${e.width}px`,this.listbox.style.top=`${e.top}px`,r+e.width>window.innerWidth||Mc(this)==="rtl"&&o-e.width>0?(this.listbox.style.right=`${o}px`,this.listbox.style.left="unset"):(this.listbox.style.left=`${r}px`,this.listbox.style.right="unset")})},this.elementInternals=this.attachInternals(),this._insertingControl=!1,this.searchTimeoutMs=500,this.searchString="",this.elementInternals.role="presentation"}filterOptions(e,o=this.enabledOptions){return this.listCollator||(this.listCollator=new Intl.Collator(ni(this),{usage:"search",sensitivity:"base"})),o.filter(r=>this.listCollator.compare(r.text.substring(0,Math.min(r.text.length,e.length)),e)===0)}focus(e){this.disabled||this.control.focus(e)}focusoutHandler(e){let o=e.relatedTarget;return this.open&&!this.contains(o)&&this.listbox.togglePopover(),!0}formResetCallback(){this.enabledOptions.forEach((e,o)=>{if(this.multiple){e.selected=!!e.defaultSelected;return}if(!e.defaultSelected){e.selected=!1;return}this.selectOption(o)}),this.setValidity()}getEnabledIndexInBounds(e,o=this.enabledOptions.length||0){return o===0?-1:(e+o)%o}inputHandler(e){this.open||this.listbox.showPopover(),this.updateFreeformOption();let o=this.control.value,r=this.enabledOptions.indexOf(this.filterOptions(o)[0]??null);return this.activeIndex=r,!0}insertControl(){if(!this._insertingControl){if(this._insertingControl=!0,this.controlSlot?.assignedNodes().forEach(e=>this.removeChild(e)),this.type===tn.combobox){Tc.render(this,this);return}Ic.render(this,this),this._insertingControl=!1}}handleSearchCharacter(e){let o=this.searchString===e.repeat(this.searchString.length);this.searchString+=e;let r=this.searchString.length>1?this.filterOptions(this.searchString):[],n=!1;if(!r.length&&o&&(r=this.filterOptions(e),n=!0),r.length){let i=this.enabledOptions[this.activeIndex],a=r.indexOf(i),s=n?r[this.getEnabledIndexInBounds(a+1,r.length)]:a>=0?i:r[0];this.activeIndex=this.enabledOptions.indexOf(s)}clearTimeout(this.searchTimeout),this.searchTimeout=setTimeout(()=>{this.searchString="",this.searchTimeout=void 0},this.searchTimeoutMs)}keydownHandler(e){let o=0;switch(e.key){case"ArrowUp":{e.preventDefault(),o=-1;break}case"ArrowDown":{e.preventDefault(),o=1;break}case" ":case"Enter":case"Tab":{if(e.key===" "){if(this.isCombobox)break;e.preventDefault()}if(this.open){if(this.selectOption(this.activeIndex,!0),this.multiple)break;return this.listbox.hidePopover(),e.key==="Tab"}this.listbox.showPopover();break}case"Escape":{this.activeIndex=this.multiple?0:this.selectedIndex,this.listbox.hidePopover();break}}if(!o)return!this.isCombobox&&e.key.length===1&&e.key!==" "&&!e.ctrlKey&&!e.metaKey&&!e.altKey&&(this.open||this.listbox.showPopover(),this.handleSearchCharacter(e.key)),!0;if(!this.open){this.listbox.showPopover();return}let r=this.activeIndex;r+=o;let n=this.getEnabledIndexInBounds(r);return n===0&&this.freeformOption?.hidden&&(n=this.getEnabledIndexInBounds(r+o)),this.activeIndex=n,!0}mousedownHandler(e){if(!(this.disabled||e.target===this.control&&!this.isCombobox))return!xt(e.target)}reportValidity(){return this.elementInternals.reportValidity()}selectOption(e=this.selectedIndex,o=!1){this.listbox.selectOption(e),this.control&&(this.control.value=this.displayValue),this.setValidity(),this.updateFreeformOption(),o&&this.$emit("change")}setValidity(e,o,r){if(!this.elementInternals)return;if(this.disabled||!this.required){this.elementInternals.setValidity({});return}let n=this.required&&this.listbox.selectedOptions.length===0;this.elementInternals.setValidity({valueMissing:n,...e},o??this.validationMessage,r??this.control)}slotchangeHandler(e){let o=e.target;Xt(this,()=>{let r=o.assignedElements().find(n=>ri(n));r&&(this.listbox=r)})}updateFreeformOption(e=this.control.value){if(this.freeformOption){if(e===""||this.filterOptions(e,this.enabledOptions.filter(o=>!o.freeform)).length){this.freeformOption.value="",this.freeformOption.selected=!1,this.freeformOption.hidden=!0;return}this.freeformOption.value=e,this.freeformOption.hidden=!1}}connectedCallback(){super.connectedCallback(),L.enqueue(()=>{this.insertControl()}),Ge(this)}disconnectedCallback(){t.AnchorPositionFallbackObserver?.disconnect(),this.debounceController?.abort(),this.searchTimeout&&(clearTimeout(this.searchTimeout),this.searchTimeout=void 0,this.searchString=""),super.disconnectedCallback()}anchorPositionFallback(e){if(t.AnchorPositionFallbackObserver||(t.AnchorPositionFallbackObserver=new IntersectionObserver(o=>{o.forEach(({boundingClientRect:r,isIntersecting:n,target:i})=>{if(ri(i)){if(r.bottom>window.innerHeight){E(i.elementInternals,"flip-block",!0);return}r.top<0&&E(i.elementInternals,"flip-block",!1)}})},{threshold:1})),e){this.debounceController=new AbortController,t.AnchorPositionFallbackObserver.observe(this.listbox),window.addEventListener("scroll",this.repositionListbox,{passive:!0,capture:!0,signal:this.debounceController.signal}),window.addEventListener("resize",this.repositionListbox,{passive:!0,signal:this.debounceController.signal}),this.repositionListbox();return}t.AnchorPositionFallbackObserver.unobserve(this.listbox),this.debounceController?.abort(),this.frameId&&(cancelAnimationFrame(this.frameId),this.frameId=void 0)}};l([je],ae.prototype,"activeDescendant",null);l([B],ae.prototype,"activeIndex",void 0);l([p({attribute:"aria-labelledby",mode:"fromView"})],ae.prototype,"ariaLabelledBy",void 0);l([B],ae.prototype,"control",void 0);l([p({mode:"boolean"})],ae.prototype,"disabled",void 0);l([je],ae.prototype,"displayValue",null);l([p({attribute:"id"})],ae.prototype,"id",void 0);l([B],ae.prototype,"indicator",void 0);l([B],ae.prototype,"indicatorSlot",void 0);l([p({attribute:"value",mode:"fromView"})],ae.prototype,"initialValue",void 0);l([B],ae.prototype,"listbox",void 0);l([p({mode:"boolean"})],ae.prototype,"multiple",void 0);l([p],ae.prototype,"name",void 0);l([B],ae.prototype,"open",void 0);l([p],ae.prototype,"placeholder",void 0);l([p({mode:"boolean"})],ae.prototype,"required",void 0);l([p],ae.prototype,"type",void 0);var on=class extends ae{};on.define(Ec);var Me={badInput:"bad-input",customError:"custom-error",patternMismatch:"pattern-mismatch",rangeOverflow:"range-overflow",rangeUnderflow:"range-underflow",stepMismatch:"step-mismatch",tooLong:"too-long",tooShort:"too-short",typeMismatch:"type-mismatch",valueMissing:"value-missing",valid:"valid"},Lc=`${m.prefix}-field`;var _c=v`
  ${I("inline-grid")}

  :host {
    color: ${j};
    align-items: center;
    gap: 0 ${se};
    justify-items: start;
    grid-template-areas: 'label' 'input' 'message';
    row-gap: ${_o};
  }

  :has([slot='message']) {
    color: ${j};
    row-gap: ${tt};
  }

  :not(::slotted([slot='label'])) {
    gap: 0;
  }

  :host([label-position='before']) {
    grid-template-areas: 'label input' 'label message';
  }

  :host([label-position='after']) {
    gap: 0;
    grid-template-areas: 'input label' 'message message';
    grid-template-columns: auto 1fr;
  }

  :host([label-position='after']) ::slotted([slot='input']) {
    margin-inline-end: ${se};
  }

  :host([label-position='below']) {
    grid-template-areas: 'input' 'label' 'message';
    justify-items: center;
  }

  :host([label-position='below']) ::slotted([slot='label']) {
    margin-block-start: ${yl};
  }

  :host(${Zl}) ::slotted([slot='label'])::after {
    content: '*' / '';
    color: ${zr};
    margin-inline-start: ${pe};
  }

  ::slotted([slot='input']) {
    grid-area: input;
  }

  ::slotted([slot='message']) {
    color: ${q};
    font-family: ${F};
    font-size: ${X};
    font-weight: ${Q};
    grid-area: message;
    line-height: ${Z};
    margin-block-start: ${_o};
  }

  :host(${Gl}:focus-within) {
    border-radius: ${z};
    outline: ${ne} solid ${Fe};
  }

  ::slotted(label),
  ::slotted([slot='label']) {
    cursor: inherit;
    display: inline-flex;
    font-family: ${F};
    font-size: ${oe};
    font-weight: ${Q};
    grid-area: label;
    line-height: ${re};
    justify-self: stretch;
    user-select: none;
  }

  :host([size='small']) ::slotted(label) {
    font-size: ${X};
    line-height: ${Z};
  }

  :host([size='large']) ::slotted(label) {
    font-size: ${fe};
    line-height: ${Se};
  }

  :host([size='large']) ::slotted(label),
  :host([weight='semibold']) ::slotted(label) {
    font-weight: ${ee};
  }

  :host(${ql}) {
    cursor: default;
  }

  ::slotted([flag]) {
    display: none;
  }

  :host(${Vl}) ::slotted([flag='${Me.badInput}']),
  :host(${jl}) ::slotted([flag='${Me.customError}']),
  :host(${Yl}) ::slotted([flag='${Me.patternMismatch}']),
  :host(${Jl}) ::slotted([flag='${Me.rangeOverflow}']),
  :host(${Ql}) ::slotted([flag='${Me.rangeUnderflow}']),
  :host(${ec}) ::slotted([flag='${Me.stepMismatch}']),
  :host(${tc}) ::slotted([flag='${Me.tooLong}']),
  :host(${oc}) ::slotted([flag='${Me.tooShort}']),
  :host(${rc}) ::slotted([flag='${Me.typeMismatch}']),
  :host(${ac}) ::slotted([flag='${Me.valueMissing}']),
  :host(${ic}) ::slotted([flag='${Me.valid}']) {
    display: block;
  }
`;var Vc=$`
  <template
    @click="${(t,e)=>t.clickHandler(e.event)}"
    @change="${(t,e)=>t.changeHandler(e.event)}"
    @focusin="${(t,e)=>t.focusinHandler(e.event)}"
    @focusout="${(t,e)=>t.focusoutHandler(e.event)}"
  >
    <slot name="label" part="label" ${ce("labelSlot")}></slot>
    <slot name="input" part="input" ${ce("slottedInputs")}></slot>
    <slot name="message" part="message" ${ce({property:"messageSlot",filter:Fo("[flag]")})}></slot>
  </template>
`;var jc={name:Lc,registry:m.registry,shadowOptions:{delegatesFocus:!0},styles:_c,template:Vc};var zt=class extends C{get slottedInputObserver(){return this._slottedInputObserver??=new MutationObserver(()=>{this.setStates()}),this._slottedInputObserver}labelSlotChanged(e,o){o&&this.input&&(this.setLabelProperties(),this.setStates())}messageSlotChanged(e,o){E(this.elementInternals,"has-message",!!o.length)}slottedInputsChanged(e,o){let r=o?.filter(n=>n.nodeType===Node.ELEMENT_NODE)??[];r?.length&&(this.input=r?.[0])}inputChanged(e,o){o&&(this.setStates(),this.setLabelProperties(),this.slottedInputObserver.observe(o,{attributes:!0,attributeFilter:["disabled","required","readonly"],subtree:!0}))}changeHandler(e){return this.setStates(),this.setValidationStates(),!0}clickHandler(e){return this===e.target&&this.input.click(),!0}constructor(){super(),this.labelSlot=[],this.elementInternals=this.attachInternals(),this.elementInternals.role="presentation"}connectedCallback(){super.connectedCallback(),this.addEventListener("invalid",this.invalidHandler,{capture:!0})}disconnectedCallback(){this.slottedInputObserver.disconnect(),this.removeEventListener("invalid",this.invalidHandler,{capture:!0}),super.disconnectedCallback()}focusinHandler(e){return this.matches(":focus-within:has(> :focus-visible)")&&E(this.elementInternals,"focus-visible",!0),!0}focusoutHandler(e){return E(this.elementInternals,"focus-visible",!1),!0}invalidHandler(e){this.messageSlot.length&&e.preventDefault(),this.setValidationStates()}async setLabelProperties(){let e=await this.getLabelableInput();e&&(e.id||=Ie("input"),this.labelSlot?.forEach(o=>{o instanceof HTMLLabelElement&&(o.htmlFor||=e.id,o.id||=`${e.id}--label`,e.setAttribute("aria-labelledby",o.id))}))}getLabelableInput(){return new Promise(e=>{if(!this.input)return e(null);if(this.input.constructor.elementIdentity!=="dropdown")return e(this.input);if(this.input.control)return e(this.input.control);new MutationObserver((o,r)=>{this.input.control&&(e(this.input.control),r.disconnect())}).observe(this.input,{childList:!0})})}setStates(){this.elementInternals&&this.input&&(E(this.elementInternals,"disabled",!!this.input.disabled),E(this.elementInternals,"readonly",!!this.input.readOnly),E(this.elementInternals,"required",!!this.input.required),E(this.elementInternals,"checked",!!this.input.checked))}setValidationStates(){if(this.input?.validity)for(let[e,o]of Object.entries(Me))E(this.elementInternals,o,this.input.validity[e])}};l([B],zt.prototype,"labelSlot",void 0);l([B],zt.prototype,"messageSlot",void 0);l([B],zt.prototype,"slottedInputs",void 0);l([B],zt.prototype,"input",void 0);var rn=class extends zt{};rn.define(jc);var Wc=v`
  ${I("inline-flex")}

  :host {
    background-color: ${M};
    border-radius: ${z};
    border: ${O} solid ${G};
    box-shadow: ${Lr};
    box-sizing: border-box;
    flex-direction: column;
    margin: 0;
    min-inline-size: 160px;
    padding: ${pe};
    row-gap: ${ie};
    width: auto;
  }

  :host([popover]) {
    inset: unset;
    overflow: auto;
  }

  @supports (anchor-name: --anchor) {
    :host([popover]) {
      position: fixed;
      max-block-size: var(--listbox-max-height, calc(50vh - anchor-size(self-block)));
      min-inline-size: anchor-size(inline);
      inset-block-start: anchor(outside);
      inset-inline-start: anchor(inside);
      position-try-fallbacks: flip-block, flip-inline, flip-inline flip-block;
    }
  }

  @supports not (anchor-name: --anchor) {
    :host([popover]) {
      margin-block-start: var(--margin-offset, 0);
      max-block-size: var(--listbox-max-height, 50vh);
      position: absolute;
    }

    :host([popover]${Ul}) {
      margin-block-start: revert;
      translate: 0 -100%;
    }
  }
`;function Bp(){return $`
    <template
      @beforetoggle="${(t,e)=>t.beforetoggleHandler(e.event)}"
      @click="${(t,e)=>t.clickHandler(e.event)}"
    >
      <slot ${K("defaultSlot")} @slotchange="${(t,e)=>t.slotchangeHandler(e.event)}"></slot>
    </template>
  `}var qc=Bp();var Uc={name:Oc,registry:m.registry,styles:Wc,template:qc};var kt=class extends C{defaultSlotChanged(){this.slotchangeHandler()}multipleChanged(e,o){this.elementInternals.ariaMultiSelectable=o?"true":"false",E(this.elementInternals,"multiple",o),L.enqueue(()=>{this.options.forEach(r=>{r.multiple=!!o})})}optionsChanged(e,o){o?.forEach((r,n)=>{r.elementInternals.ariaPosInSet=`${n+1}`,r.elementInternals.ariaSetSize=`${o.length}`})}beforetoggleHandler(e){if(!this.dropdown)return!0;if(this.dropdown.disabled){this.dropdown.open=!1;return}return this.dropdown.open=e.newState==="open",!0}get enabledOptions(){return this.options?.filter(e=>!e.disabled)??Array.from(this.querySelectorAll("*")).filter(e=>xt(e)&&!e.disabled)??[]}get selectedOptions(){return this.options?.filter(e=>e.selected)??[]}clickHandler(e){if(this.dropdown)return!0;let o=e.target;return xt(o)&&this.selectOption(this.enabledOptions.indexOf(o)),!0}constructor(){super(),this.elementInternals=this.attachInternals(),this.elementInternals.role="listbox"}connectedCallback(){super.connectedCallback(),Xt(this,()=>{this.id=this.id||Ie("listbox-")},{shallow:!0})}handleChange(e,o){if(o==="multiple"){this.multiple=e.multiple;return}}selectOption(e=this.selectedIndex){let o=this.selectedIndex;if(!this.multiple)this.enabledOptions.forEach((r,n)=>{let i=n===e;r.selected=i,i&&(o=n)});else{let r=this.enabledOptions[e];r&&(r.selected=!r.selected),o=e}this.selectedIndex=o}slotchangeHandler(e){Xt(this,()=>{if(this.defaultSlot){let o=this.defaultSlot.assignedElements().filter(r=>xt(r));this.options=o}})}};l([B],kt.prototype,"defaultSlot",void 0);l([B],kt.prototype,"multiple",void 0);l([B],kt.prototype,"options",void 0);l([B],kt.prototype,"selectedIndex",void 0);l([B],kt.prototype,"dropdown",void 0);kt.define(Uc);var Gc=`${m.prefix}-message-bar`;var Xc=v`
  :host {
    display: grid;
    box-sizing: border-box;
    font-family: ${F};
    font-size: ${X};
    line-height: ${Z};
    width: 100%;
    background: ${mt};
    color: ${q};
    border: 1px solid ${Re};
    padding-inline: ${se};
    border-radius: ${z};
    min-height: 36px;
    align-items: center;
    grid-template: 'icon body actions dismiss' / auto 1fr auto auto;
    contain: layout style paint;
  }

  :host([shape='square']) {
    border-radius: 0;
  }

  :host([intent='success']) {
    background-color: ${Er};
    border-color: ${Va};
  }

  :host([intent='warning']) {
    background-color: ${Or};
    border-color: ${Hr};
  }

  :host([intent='error']) {
    background-color: ${Tr};
    border-color: ${Ir};
  }

  :host([layout='multiline']) {
    grid-template-areas:
      'icon body dismiss'
      'actions actions actions';
    grid-template-columns: auto 1fr auto;
    grid-template-rows: auto auto 1fr;
    padding-block: ${fo};
    padding-inline: ${se};
  }

  .content {
    grid-area: body;
    padding-block: ${fo};
    padding-inline: 0;
  }

  :host([layout='multiline']) .content {
    padding: 0;
  }

  ::slotted([slot='icon']) {
    display: flex;
    grid-area: icon;
    flex-direction: column;
    align-items: center;
    color: ${q};
    margin-inline-end: ${lt};
  }

  :host([layout='multiline']) ::slotted([slot='icon']) {
    align-items: start;
    height: 100%;
  }

  ::slotted([slot='dismiss']) {
    grid-area: dismiss;
  }

  .actions {
    grid-area: actions;
    display: flex;
    justify-self: end;
    margin-inline-end: ${lt};
    gap: ${lt};
  }

  :host([layout='multiline']) .actions {
    margin-block-start: ${fo};
    margin-inline-end: 0;
  }

  :host([layout='multiline']) ::slotted([slot='dismiss']) {
    align-items: start;
    height: 100%;
  }

  ::slotted(*) {
    font-size: inherit;
  }
`;function Pp(){return $`
    <slot name="icon"></slot>
    <div class="content">
      <slot></slot>
    </div>
    <div class="actions">
      <slot name="actions"></slot>
    </div>
    <slot name="dismiss"></slot>
  `}var Yc=Pp();var Kc={name:Gc,registry:m.registry,styles:Xc,template:Yc};var nn=class extends C{constructor(){super(),this.elementInternals=this.attachInternals(),this.dismissMessageBar=()=>{this.$emit("dismiss",{})},this.elementInternals.role="status"}};nn.define(Kc);var Jc=v`
  ${I("inline-grid")}

  :host {
    -webkit-tap-highlight-color: transparent;
    ${Qr}
    align-items: center;
    background-color: ${M};
    border-radius: ${z};
    box-sizing: border-box;
    color: ${Je};
    column-gap: ${pe};
    cursor: pointer;
    grid-template-areas: 'indicator start content';
    grid-template-columns: auto auto 1fr;
    min-height: 32px;
    padding: ${ge};
    text-align: start;
  }

  .content {
    grid-area: content;
    line-height: 1;
  }

  ::slotted([slot='start']) {
    grid-area: start;
  }

  :host(:hover) {
    background-color: ${Sr};
    color: ${yr};
  }

  :host(:active) {
    background-color: ${$r};
    color: ${xr};
  }

  :host(${P}) {
    background-color: ${M};
    color: ${U};
    cursor: default;
  }

  .checkmark-16-filled {
    fill: currentColor;
    width: 16px;
  }

  slot[name='checked-indicator'] > *,
  ::slotted([slot='checked-indicator']) {
    aspect-ratio: 1;
    flex: 0 0 auto;
    grid-area: indicator;
    visibility: hidden;
  }

  :host(${Yr}) :is(slot[name='checked-indicator'] > *, ::slotted([slot='checked-indicator'])) {
    visibility: visible;
  }

  :host(${Gt}) .checkmark-16-filled,
  :host(:not(${Gt})) .checkmark-12-regular {
    display: none;
  }

  :host(${Gt}) .checkmark-12-regular {
    background-color: ${M};
    border-radius: ${Ce};
    border: ${O} solid ${Ne};
    box-sizing: border-box;
    cursor: pointer;
    fill: transparent;
    position: relative;
    visibility: visible;
    width: 16px;
  }

  :host(${Gt}${Yr}) .checkmark-12-regular {
    background-color: ${Vt};
    border-color: ${ke};
    fill: ${We};
  }

  :host(${P}${Gt}) .checkmark-12-regular {
    border-color: ${ue};
  }

  :host(${P}${Gt}${Yr}) .checkmark-12-regular {
    background-color: ${st};
  }

  :host([active]) {
    border: ${ne} solid ${Fe};
  }

  @supports (selector(:host(:has(*)))) {
    :host(:has([slot='start']:not([size='16']))) {
      column-gap: ${ge};
    }
  }

  :host(${Wl}) {
    column-gap: ${ge};
    grid-template-areas:
      'indicator start content'
      'indicator start description';
  }

  ::slotted([slot='description']) {
    color: ${q};
    grid-area: description;
    ${Zr}
  }

  @media (forced-colors: active) {
    :host(${P}) {
      color: GrayText;
    }
  }
`;var Np=$.partial(`
  <svg aria-hidden="true" class="checkmark-16-filled" viewBox="0 0 16 16">
    <path
      d="M14.046 3.486a.75.75 0 0 1-.032 1.06l-7.93 7.474a.85.85 0 0 1-1.188-.022l-2.68-2.72a.75.75 0 1 1 1.068-1.053l2.234 2.267l7.468-7.038a.75.75 0 0 1 1.06.032"
    />
  </svg>
  <svg aria-hidden="true" class="checkmark-12-regular" viewBox="0 0 12 12">
    <path
      d="M9.854 3.146a.5.5 0 0 1 0 .708l-4.5 4.5a.5.5 0 0 1-.708 0l-2-2a.5.5 0 1 1 .708-.708L5 7.293l4.146-4.147a.5.5 0 0 1 .708 0"
    />
  </svg>
`);function Fp(t={}){return $`
    <slot name="checked-indicator">${He(t.checkedIndicator)}</slot>
    ${Ue(t)}
    <div class="content" part="content">
      <slot ${ce({property:"freeformOutputs",filter:Fo("output")})}></slot>
    </div>
    <div class="description" part="description">
      <slot name="description" ${ce("descriptionSlot")}></slot>
    </div>
  `}var Qc=Fp({checkedIndicator:Np});var Zc={name:Hc,registry:m.registry,styles:Jc,template:Qc};var me=class extends C{currentSelectedChanged(e,o){this.selected=!!o}defaultSelectedChanged(e,o){this.selected=!!o}descriptionSlotChanged(e,o){E(this.elementInternals,"description",!!o?.length)}disabledChanged(e,o){this.elementInternals.ariaDisabled=this.disabled?"true":"false",E(this.elementInternals,"disabled",this.disabled),this.setFormValue(!this.disabled&&this.selected?this.value:null)}disabledAttributeChanged(e,o){this.disabled=!!o}initialValueChanged(e,o){this._value=o}multipleChanged(e,o){E(this.elementInternals,"multiple",o),this.selected=!1}get form(){return this.elementInternals.form}static{this.formAssociated=!0}get labels(){return Object.freeze(Array.from(this.elementInternals.labels))}get selected(){return w.track(this,"selected"),!!this.currentSelected}set selected(e){this.currentSelected=e,L.enqueue(()=>{this.elementInternals&&(this.setFormValue(e?this.value:null),this.elementInternals.ariaSelected=e?"true":"false",E(this.elementInternals,"selected",e))}),w.notify(this,"selected")}get text(){return this.freeform?this.value.replace(/\s+/g," ").trim():(this.textAttribute??this.textContent)?.replace(/\s+/g," ").trim()??""}get value(){return w.track(this,"value"),this._value??this.text}set value(e){this._value=e,this.$fastController.isConnected&&(this.setFormValue(this.selected?e:null),this.freeformOutputs?.forEach(o=>{o.value=e}),w.notify(this,"value"))}connectedCallback(){super.connectedCallback(),this.freeform&&(this.value="",this.hidden=!0,this.selected=!1)}constructor(){super(),this.id=Ie("option-"),this.initialValue="",this.multiple=!1,this.elementInternals=this.attachInternals(),this._value=this.initialValue,this.elementInternals.role="option"}setFormValue(e,o){if(this.disabled){this.elementInternals.setFormValue(null);return}this.elementInternals.setFormValue(e,e??o)}toggleSelected(e=!this.selected){this.selected=e}};l([p({attribute:"current-selected",mode:"boolean"})],me.prototype,"currentSelected",void 0);l([p({attribute:"selected",mode:"boolean"})],me.prototype,"defaultSelected",void 0);l([B],me.prototype,"descriptionSlot",void 0);l([B],me.prototype,"disabled",void 0);l([p({attribute:"disabled",mode:"boolean"})],me.prototype,"disabledAttribute",void 0);l([p({attribute:"form"})],me.prototype,"formAttribute",void 0);l([p({mode:"boolean"})],me.prototype,"freeform",void 0);l([p({attribute:"id"})],me.prototype,"id",void 0);l([p({attribute:"value",mode:"fromView"})],me.prototype,"initialValue",void 0);l([B],me.prototype,"multiple",void 0);l([p],me.prototype,"name",void 0);l([B],me.prototype,"start",void 0);l([p({attribute:"text",mode:"fromView"})],me.prototype,"textAttribute",void 0);me.define(Zc);var ed=`${m.prefix}-spinner`;var td=v`
  ${I("inline-flex")}

  :host {
    --duration: 1.5s;
    --indicatorSize: ${Ae};
    --size: 32px;
    height: var(--size);
    width: var(--size);
    contain: strict;
    content-visibility: auto;
  }

  :host([size='tiny']) {
    --indicatorSize: ${ne};
    --size: 20px;
  }
  :host([size='extra-small']) {
    --indicatorSize: ${ne};
    --size: 24px;
  }
  :host([size='small']) {
    --indicatorSize: ${ne};
    --size: 28px;
  }
  :host([size='large']) {
    --indicatorSize: ${Ae};
    --size: 36px;
  }
  :host([size='extra-large']) {
    --indicatorSize: ${Ae};
    --size: 40px;
  }
  :host([size='huge']) {
    --indicatorSize: ${Lo};
    --size: 44px;
  }

  .progress,
  .background,
  .spinner,
  .start,
  .end,
  .indicator {
    position: absolute;
    inset: 0;
  }

  .progress,
  .spinner,
  .indicator {
    animation: none var(--duration) infinite ${At};
  }

  .progress {
    animation-timing-function: linear;
    animation-name: spin-linear;
  }

  .background {
    border: var(--indicatorSize) solid ${Fr};
    border-radius: 50%;
  }

  :host([appearance='inverted']) .background {
    border-color: rgba(255, 255, 255, 0.2);
  }

  .spinner {
    animation-name: spin-swing;
  }

  .start {
    overflow: hidden;
    right: 50%;
  }

  .end {
    overflow: hidden;
    left: 50%;
  }

  .indicator {
    color: ${Nr};
    box-sizing: border-box;
    border-radius: 50%;
    border: var(--indicatorSize) solid transparent;
    border-block-start-color: currentcolor;
    border-right-color: currentcolor;
  }

  :host([appearance='inverted']) .indicator {
    color: ${Ea};
  }

  .start .indicator {
    rotate: 135deg; /* Starts 9 o'clock */
    inset: 0 -100% 0 0;
    animation-name: spin-start;
  }

  .end .indicator {
    rotate: 135deg; /* Ends at 3 o'clock */
    inset: 0 0 0 -100%;
    animation-name: spin-end;
  }

  @keyframes spin-linear {
    100% {
      transform: rotate(360deg);
    }
  }

  @keyframes spin-swing {
    0% {
      transform: rotate(-135deg);
    }
    50% {
      transform: rotate(0deg);
    }
    100% {
      transform: rotate(225deg);
    }
  }

  @keyframes spin-start {
    0%,
    100% {
      transform: rotate(0deg);
    }
    50% {
      transform: rotate(-80deg);
    }
  }

  @keyframes spin-end {
    0%,
    100% {
      transform: rotate(0deg);
    }
    50% {
      transform: rotate(70deg);
    }
  }

  @media (forced-colors: active) {
    .background {
      display: none;
    }
    .indicator {
      border-color: Canvas;
      border-block-start-color: Highlight;
      border-right-color: Highlight;
    }
  }
`;var od=$`
  <slot name="indicator">
    <div class="background"></div>
    <div class="progress">
      <div class="spinner">
        <div class="start">
          <div class="indicator"></div>
        </div>
        <div class="end">
          <div class="indicator"></div>
        </div>
      </div>
    </div>
  </slot>
`;var rd={name:ed,registry:m.registry,styles:td,template:od};var an=class extends C{constructor(){super(),this.elementInternals=this.attachInternals(),this.elementInternals.role="progressbar"}};var sn=class extends an{};sn.define(rd);var nd=`${m.prefix}-switch`;var id=v`
  ${I("inline-flex")}

  :host {
    box-sizing: border-box;
    align-items: center;
    flex-direction: row;
    outline: none;
    user-select: none;
    contain: content;
    padding: 0 ${ie};
    width: 40px;
    height: 20px;
    background-color: ${xe};
    border: 1px solid ${Ne};
    border-radius: ${he};
  }

  :host(:enabled) {
    cursor: pointer;
  }

  :host(:hover) {
    background: none;
    border-color: ${Qe};
  }
  :host(:active) {
    border-color: ${Ze};
  }
  :host(${P}),
  :host([readonly]) {
    border: 1px solid ${ue};
    background-color: none;
    pointer: default;
  }
  :host(${_}) {
    background: ${Vt};
    border-color: ${Vt};
  }
  :host(${_}:hover) {
    background: ${jt};
    border-color: ${jt};
  }
  :host(${_}:active) {
    background: ${Wt};
    border-color: ${Wt};
  }
  :host(${_}${P}) {
    background: ${st};
    border-color: ${ue};
  }
  .checked-indicator {
    height: 14px;
    width: 14px;
    border-radius: 50%;
    margin-inline-start: 0;
    background-color: ${q};
    transition-duration: ${Ct};
    transition-timing-function: ${At};
    transition-property: margin-inline-start;
  }
  :host(${_}) .checked-indicator {
    background-color: ${We};
    margin-inline-start: calc(100% - 14px);
  }
  :host(${_}:hover) .checked-indicator {
    background: ${Sa};
  }
  :host(${_}:active) .checked-indicator {
    background: ${$a};
  }
  :host(:hover) .checked-indicator {
    background-color: ${ya};
  }
  :host(:active) .checked-indicator {
    background-color: ${xa};
  }
  :host(${P}) .checked-indicator,
  :host([readonly]) .checked-indicator {
    background: ${U};
  }
  :host(${_}${P}) .checked-indicator {
    background: ${U};
  }

  :host(:focus-visible) {
    outline: none;
  }

  :host(:not([slot='input']):focus-visible) {
    border-color: ${G};
    outline: ${ne} solid ${G};
    outline-offset: 1px;
    box-shadow: ${ho}, 0 0 0 2px ${Fe};
  }

  @media (forced-colors: active) {
    :host {
      border-color: InactiveBorder;
    }
    :host(${_}),
    :host(${_}:active),
    :host(${_}:hover) {
      background: Highlight;
      border-color: Highlight;
    }
    .checked-indicator,
    :host(:hover) .checked-indicator,
    :host(:active) .checked-indicator {
      background-color: CanvasText;
    }
    :host(${_}) .checked-indicator,
    :host(${_}:hover) .checked-indicator,
    :host(${_}:active) .checked-indicator {
      background-color: HighlightText;
    }
    :host(${P}) .checked-indicator,
    :host(${_}${P}) .checked-indicator {
      background-color: GrayText;
    }
  }
`;function Cp(t={}){return $`
    <template
      @click="${(e,o)=>e.clickHandler(o.event)}"
      @input="${(e,o)=>e.inputHandler(o.event)}"
      @keydown="${(e,o)=>e.keydownHandler(o.event)}"
      @keyup="${(e,o)=>e.keyupHandler(o.event)}"
    >
      <slot name="switch">${He(t.switch)}</slot>
    </template>
  `}var ad=Cp({switch:'<span class="checked-indicator" part="checked-indicator"></span>'});var sd={name:nd,registry:m.registry,styles:id,template:ad};var ln=class extends Le{constructor(){super(),this.elementInternals.role="switch"}};ln.define(sd);function xo(t,e="-tab"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var ld=`${m.prefix}-tab`;var cd=v`
  ${I("inline-flex")}

  :host {
    position: relative;
    flex-direction: row;
    align-items: center;
    cursor: pointer;
    box-sizing: border-box;
    justify-content: center;
    line-height: ${re};
    font-family: ${F};
    font-size: ${oe};
    color: ${Je};
    fill: currentcolor;
    grid-row: 1;
    padding: ${se} ${Te};
    border-radius: ${z};
    gap: 4px;
  }

  :host .tab-content {
    display: inline-flex;
    flex-direction: column;
    padding: 0 2px;
    grid-column: 3;
  }

  :host([aria-selected='true']) {
    color: ${j};
    font-weight: ${ee};
  }

  /* adds hidden textContent to prevent shifting ui on bold / unbolding of text */
  :host .tab-content::after {
    content: var(--textContent);
    visibility: hidden;
    height: 0;
    line-height: ${re};
    font-weight: ${ee};
  }

  :host([aria-selected='true'])::after {
    background-color: ${ke};
    border-radius: ${he};
    content: '';
    inset: 0;
    position: absolute;
    z-index: 2;
  }

  :host([aria-selected='false']:hover)::after {
    background-color: ${et};
    border-radius: ${he};
    content: '';
    inset: 0;
    position: absolute;
    z-index: 1;
  }

  /*
   * TODO: Remove '(text-size-adjust: auto)' after this bug is fixed:
   * https://bugs.webkit.org/show_bug.cgi?id=298646
   * Also remove the same trick from tablist.styles.ts.
   * Using '@supports (text-size-adjust: auto)' here to exclude Safari 26 from
   * using CSS Anchor Positioning here because it crashes.
   */
  @supports (anchor-name: --a) and (text-size-adjust: auto) {
    :host([aria-selected='true'])::after {
      background-color: transparent;
    }

    :host([aria-selected='true']:hover)::after {
      background-color: ${et};
    }
  }

  :host([aria-selected='true'][disabled])::after {
    background-color: ${U};
  }

  ::slotted([slot='start']) {
    grid-column: 2;
  }

  ::slotted([slot='end']) {
    grid-column: -1;
  }

  ::slotted([slot='start']),
  ::slotted([slot='end']) {
    display: flex;
  }
  :host([disabled]) {
    cursor: not-allowed;
    fill: ${U};
    color: ${U};
    pointer-events: none;
  }

  :host([disabled]:hover)::after {
    background-color: unset;
  }

  :host(:focus) {
    outline: none;
  }

  :host(:focus-visible) {
    border-radius: ${Ce};
    box-shadow: 0 0 0 3px ${Fe};
    outline: 1px solid ${Ar};
  }

  @media (forced-colors: active) {
    :host([aria-selected='true'])::after {
      background-color: Highlight;
    }
  }
`;function Ap(t={}){return $`
    <template>
      ${Ue(t)}
      <span class="tab-content"><slot></slot></span>
      ${dt(t)}
    </template>
  `}var dd=Ap({});var ud={name:ld,registry:m.registry,styles:cd,template:dd};var ko=class extends C{disabledChanged(e,o){this.setDisabledSideEffect(o)}constructor(){super(),this.elementInternals=this.attachInternals(),this.elementInternals.role="tab"}connectedCallback(){super.connectedCallback(),this.slot||="tab",this.role??="tab",this.setDisabledSideEffect(this.disabled),this.styles&&this.$fastController.removeStyles(this.styles),this.styles=v`
      :host {
        --textContent: '${this.textContent}';
      }
    `,this.$fastController.addStyles(this.styles),Ge(this)}setDisabledSideEffect(e){e?this.setAttribute("aria-disabled","true"):this.removeAttribute("aria-disabled"),this.tabIndex=e&&this.getAttribute("aria-selected")!=="true"?-1:0}};l([p({mode:"boolean"})],ko.prototype,"disabled",void 0);ut(ko,qe);ko.define(ud);var Xo=Kr,pd=`${m.prefix}-tablist`;var hd=v`
  ${I("flex")}

  :host {
    --tabPaddingInline: ${Te};
    --tabPaddingBlock: ${se};
    --tabIndicatorInsetInline: var(--tabPaddingInline);
    --tabIndicatorInsetBlock: 0;
    box-sizing: border-box;
    color: ${Je};
    flex-direction: row;
    position: relative;
  }

  :host([size='small']) {
    --tabPaddingBlock: ${Ft};
    --tabPaddingInline: ${ge};
  }

  :host([size='large']) {
    --tabPaddingBlock: ${xl};
    --tabPaddingInline: ${Te};
  }

  :host([orientation='vertical']) {
    --tabPaddingBlock: ${tt};
    --tabIndicatorInsetBlock: ${tt};
    --_col-start-width: 0px;
    display: grid;
    grid-template-columns: ${Te} var(--_col-start-width) 1fr auto ${Te};
  }

  :host(:has([slot='start'])) {
    --_col-start-width: 24px;
  }

  @scope {
    :scope:has([slot='start']) {
      --_col-start-width: 24px;
    }
  }

  :host([orientation='vertical'][size='small']) {
    --tabPaddingBlock: ${_o};
    --tabIndicatorInsetBlock: ${Ft};
  }

  :host([orientation='vertical'][size='large']) {
    --tabPaddingBlock: ${tt};
    --tabIndicatorInsetBlock: ${fo};
  }

  ::slotted([slot='tab']) {
    padding-inline: var(--tabPaddingInline);
    padding-block: var(--tabPaddingBlock);
  }

  :host([orientation='vertical']) ::slotted([role='tab']) {
    justify-content: flex-start;
    display: grid;
    gap: 0;
    grid-column: 1 / -1;
    grid-template-columns: subgrid;
    grid-row: unset;
    padding-inline: 0;
  }

  :host ::slotted([slot='tab'])::after {
    height: ${Ae};
    margin-block-start: auto;
  }

  :host([orientation='vertical']) ::slotted([slot='tab'])::after {
    width: ${Ae};
    height: unset;
    margin-block-start: unset;
  }

  /* ::before adds a secondary indicator placeholder that appears right after click on the active tab */
  :host ::slotted([slot='tab'])::before {
    height: ${Ae};
    border-radius: ${he};
    content: '';
    inset-inline: var(--tabIndicatorInsetInline);
    inset-block: var(--tabIndicatorInsetBlock);
    position: absolute;
    margin-top: auto;
  }

  :host ::slotted([slot='tab'])::before {
    inset-inline: var(--tabIndicatorInsetInline);
    inset-block: var(--tabIndicatorInsetBlock);
  }

  :host ::slotted([slot='tab'][aria-selected='true'])::before {
    background-color: ${U};
  }

  :host ::slotted([slot='tab'][aria-selected='false']:hover)::after {
    height: ${Ae};
    margin-block-start: auto;
    transform-origin: left;
  }

  :host([orientation='vertical']) ::slotted([slot='tab'])::before,
  :host([orientation='vertical']) ::slotted([slot='tab'][aria-selected='false']:hover)::after {
    height: unset;
    width: ${Ae};
    margin-inline-end: auto;
    transform-origin: top;
  }

  :host([size='small']) ::slotted([slot='tab']) {
    font-size: ${oe};
    line-height: ${re};
  }

  :host([size='large']) ::slotted([slot='tab']) {
    font-size: ${fe};
    line-height: ${Se};
  }

  /* horizontal spacing for indicator */
  :host ::slotted([slot='tab'])::after,
  :host ::slotted([slot='tab'])::before,
  :host ::slotted([slot='tab']:hover)::after {
    inset-inline: var(--tabIndicatorInsetInline);
  }

  :host([orientation='vertical']) ::slotted([slot='tab'])::after,
  :host([orientation='vertical']) ::slotted([slot='tab'])::before,
  :host([orientation='vertical']) ::slotted([slot='tab']:hover)::after {
    inset-inline: 0;
    inset-block: var(--tabIndicatorInsetBlock);
  }

  /* disabled styles */
  :host([disabled]) {
    cursor: not-allowed;
    color: ${U};
  }

  :host([disabled]) ::slotted([slot='tab']) {
    pointer-events: none;
    cursor: not-allowed;
    color: ${U};
  }

  :host([disabled]) ::slotted([slot='tab']:after) {
    background-color: ${U};
  }

  :host([disabled]) ::slotted([slot='tab'][aria-selected='true'])::after {
    background-color: ${U};
  }

  :host([disabled]) ::slotted([slot='tab']:hover):before {
    content: unset;
  }

  :host([appearance='subtle']) ::slotted([slot='tab']:hover) {
    background-color: ${Br};
    color: ${vr};
    fill: ${ka};
  }

  :host([appearance='subtle']) ::slotted([slot='tab']:active) {
    background-color: ${Do};
    fill: ${Do};
    color: ${j};
  }

  /*
   * TODO: Remove '(text-size-adjust: auto)' after this bug is fixed:
   * https://bugs.webkit.org/show_bug.cgi?id=298646
   * Also remove the same trick from tab.styles.ts.
   * Using '@supports (text-size-adjust: auto)' here to exclude Safari 26.0 from
   * using CSS Anchor Positioning here because it crashes.
   */
  @supports (anchor-name: --a) and (text-size-adjust: auto) {
    ::slotted([slot='tab'][aria-selected='true']) {
      anchor-name: --tab;
    }

    :host::after {
      background-color: ${ke};
      content: '';
      inline-size: 100%;
      inset-block: auto anchor(end);
      inset-inline: anchor(center) auto;
      position: fixed;
      position-anchor: --tab;
      transform: translateX(-50%);
      transition-property: inset-inline, width;
      transition-duration: ${kl};
      transition-timing-function: ${_r};
      z-index: 3;

      /* These styles should be in sync with tab.styles.ts’s :host::after */
      border-radius: ${he};
      width: calc(anchor-size() - var(--tabIndicatorInsetInline) * 2);
      height: ${Ae};
    }

    :host(:dir(rtl))::after {
      transform: translateX(50%);
    }

    :host([orientation='vertical'])::after {
      inset-block: anchor(center) auto;
      inset-inline: anchor(start) auto;
      transform: translateY(-50%);
      transition-property: inset-block, height;

      /* These styles should be in sync with #vertical-tab-highlight above */
      width: ${Ae};
      height: calc(anchor-size() - var(--tabIndicatorInsetBlock) * 2);
    }

    :host([disabled])::after {
      background-color: ${U};
    }
  }
`;var fd=$`
  <template
    @click="${(t,e)=>t.handleClick(e.event)}"
    @focusin="${(t,e)=>t.handleFocusIn(e.event)}"
  >
    <slot name="tab" ${ce("slottedTabs")}></slot>
  </template>
`;var gd={name:pd,registry:m.registry,styles:hd,template:fd};var So={INFERRED_ROLE:"data-fg-ir",ITEM:"data-fg-item",AUTHOR_TABINDEX:"data-fg-ati",SEGMENT:"data-fg-seg",SEGMENT_START:"data-fg-segs"},St={TOOLBAR:"toolbar",TABLIST:"tablist",RADIOGROUP:"radiogroup",LISTBOX:"listbox",MENU:"menu",MENUBAR:"menubar",NONE:"none"},X0=[St.TOOLBAR,St.TABLIST,St.RADIOGROUP,St.LISTBOX,St.MENU,St.MENUBAR,St.NONE];function cn(t,e){return t.contains(e)}function md(){return"focusgroup"in(globalThis?.HTMLElement?.prototype??{})||"focusGroup"in(globalThis?.HTMLElement?.prototype??{})}function bd(t,e,o){let r="forward",n="backward",i="block",a="inline";if(Tp(t.composedPath()[0]))return t.key==="Tab"?t.shiftKey?n:r:null;if(t.shiftKey||t.ctrlKey||t.metaKey)return null;let{writingMode:s,direction:u}=window.getComputedStyle(e),d=!s.startsWith("horizontal-"),c=u==="rtl",y=d?i:a,x=d?a:i,N=d?s.endsWith("-rl")!==c:c,g=d&&c,k={ArrowUp:{axis:x,dir:g?r:n},ArrowDown:{axis:x,dir:g?n:r},ArrowLeft:{axis:y,dir:N?r:n},ArrowRight:{axis:y,dir:N?n:r},Home:{dir:"start"},End:{dir:"end"}}[t.key];return!k||o&&k.axis&&k.axis!==o?null:k.dir}function Tp(t){return t?.nodeType===Node.ELEMENT_NODE&&(["INPUT","TEXTAREA","SELECT"].includes(t.nodeName)&&!["checkbox","radio"].includes(t.getAttribute("type"))||t.isContentEditable||["AUDIO","VIDEO"].includes(t.nodeName)&&t.hasAttribute("controls")||["IFRAME","OBJECT"].includes(t.nodeName))}globalThis.__FOCUSGROUP_POLYFILL__??={o:new Set,b:!1};var vd=globalThis.__FOCUSGROUP_POLYFILL__;var Ip=vd.o;function dn(){for(let t of Ip)t.takeRecords()}var ii=class{#t;#e;#n=null;#p=void 0;#c=!1;#s=!0;#r;#o=null;#i=!1;#l=null;#h=new AbortController;#d;#u;constructor(t,e,o={}){if(md()||!t)return;this.#t=t,this.#e=e,this.#d=o.decorateOwner,this.#u=o.decorateItem,this.#f(o.definition),this.#d?.(this.#t,this.#n),this.#g();let r={signal:this.#h.signal};this.#t.addEventListener("keydown",this.#y.bind(this),r),this.#t.addEventListener("focusin",this.#x.bind(this),r),this.#t.addEventListener("focusout",this.#k.bind(this),r)}disconnect(){this.#a(),this.#h.abort(),this.#e?.disconnect?.(),this.#t=null}update(t={}){if(this.#t){if(t.definition!==void 0&&(this.#f(t.definition),this.#d?.(this.#t,this.#n)),t.authorTabindexChanges)for(let e of t.authorTabindexChanges)e.setAttribute(So.AUTHOR_TABINDEX,e.getAttribute("tabindex")??"none");this.#m(),this.#g()}}#f(t){this.#n=t?.behavior??null,this.#c=t?.wrap??!1,this.#p=t?.axis,this.#s=t?.memory??!0,this.#s||(this.#o=null)}#g(){if(!this.#n||this.#n===St.NONE){this.#m();return}this.#e.decorate?.();for(let{element:e,segmentBoundary:o}of this.#e.items())this.#u?.(e,this.#n),e.setAttribute(So.AUTHOR_TABINDEX,e.getAttribute("tabindex")??"none"),e.tabIndex=o?0:-1;(!this.#o?.isConnected||!(this.#e.isItem?.(this.#o)??this.#e.contains(this.#o)))&&(this.#o=null);let t=this.#o??this.#e.start??this.#e.first?.()??null;t&&(t.tabIndex=0,this.#r=t,this.#a(),this.#b(t)),this.#e.flush?.()}#m(){this.#a();let t=!1;for(let{element:e}of this.#e.items()){t=!0,this.#u?.(e,null);let o=e.getAttribute(So.AUTHOR_TABINDEX);o&&(o==="none"?e.removeAttribute("tabindex"):e.setAttribute("tabindex",o),e.removeAttribute(So.AUTHOR_TABINDEX))}this.#e.undecorate?.(),t&&this.#e.flush?.()}#y(t){let e=t.composedPath()[0];if(t.defaultPrevented||e===this.#t||!this.#e.contains(e))return;let o;switch(bd(t,e,this.#p)){case"start":o=this.#e.first();break;case"end":o=this.#e.last();break;case"forward":o=this.#e.next(e),!o&&this.#c&&(o=this.#e.first());break;case"backward":o=this.#e.previous(e),!o&&this.#c&&(o=this.#e.last());break}o&&o!==e&&(this.#v(e,o,!0),this.#o=o,t.preventDefault())}#x(t){let e=t.composedPath()[0];if(e===this.#t&&this.#i&&(!t.relatedTarget||!cn(this.#t,t.relatedTarget))){let r=this.#o||this.#r;this.#a(),r&&r.focus(),t.stopPropagation();return}if(!this.#e.contains(e))return;this.#i&&this.#a();let o=this.#o;if(this.#o=e,o!==e&&e.tabIndex<0){let r=o??this.#r;r&&this.#v(r,e)}}#k(t){if(!t.relatedTarget||!cn(this.#t,t.relatedTarget)){let r=this.#s?this.#o||this.#r:this.#r;r&&this.#b(r)}if(t.relatedTarget&&cn(this.#t,t.relatedTarget)||this.#s||!this.#r)return;let e=this.#o;this.#o=null;let o=this.#e.start??this.#e.first?.()??null;if(e!==this.#r||o!==this.#r){for(let{element:r,segmentBoundary:n}of this.#e.items())r.tabIndex=n?0:-1;o&&(o.tabIndex=0,this.#r=o),this.#e.flush?.()}}#b(t){let e=(t.assignedSlot??t).getRootNode(),o=e instanceof ShadowRoot&&e.host.hasAttribute(So.AUTHOR_TABINDEX);this.#i||!o||(this.#l=this.#t.getAttribute("tabindex"),this.#t.tabIndex=0,this.#i=!0,dn())}#a(){this.#i&&(this.#l!==null?this.#t.setAttribute("tabindex",this.#l):this.#t.removeAttribute("tabindex"),this.#i=!1,this.#l=null,this.#e.flush?.(),dn())}#v(t,e,o=!1){e.tabIndex=0,o&&e.focus(),t.tabIndex=this.#e.sameSegment?.(t,e)??!0?-1:0,this.#a(),dn()}};var un=class{constructor(e,o){this.getItems=e,this.getStart=o}get start(){return this.getStart?.()??null}first(){return this.getItems()[0]??null}last(){let e=this.getItems();return e[e.length-1]??null}next(e){let o=this.getItems(),r=o.indexOf(e);return r===-1?null:o[r+1]??null}previous(e){let o=this.getItems(),r=o.indexOf(e);return r<=0?null:o[r-1]??null}*items(){for(let e of this.getItems())yield{element:e}}contains(e){return this.getItems().includes(e)}};var $t=class extends C{disabledChanged(e,o){this.elementInternals&&E(this.elementInternals,"disabled",o),this.setTabs({forceDisabled:!0})}orientationChanged(e,o){this.elementInternals&&(this.elementInternals.ariaOrientation=o??Xo.horizontal,Xr(this.elementInternals,e,o,Xo)),this.setTabs()}activeidChanged(e,o){this.tabs?.length>0&&this.changeTab(e,o)}slottedTabsChanged(e,o){this.tabs=o?.filter(r=>xo(r))??[]}tabsChanged(e,o){this.tabs?.length>0&&this.setTabs({connectToPanel:!0})}setTabs({connectToPanel:e=!1,forceDisabled:o=!1}={}){if(!this.tabs)return;let r=this.getRootNode(),n="";for(let i of this.tabs){if(i.slot!=="tab")continue;i.id||=Ie("tab-"),o?i.disabled=this.disabled:i.disabled=i.disabled||this.disabled,!n&&!i.disabled&&(n=i.id);let a=this.activeid===i.id;if(i.toggleAttribute("focusgroupstart",a),i.setAttribute("aria-selected",a.toString()),e){let s=i.getAttribute("aria-controls")??"",u=r.getElementById(s);s&&u&&(u.role??="tabpanel",u.hidden=this.activeid!==i.id,this.tabPanelMap.set(i,u))}}this.disabled||(this.activeid?this.changeTab(void 0,this.activeid):n&&(this.activeid=n))}handleFocusIn(e){let o=e.target;!xo(o)||o.disabled||(this.activeid=o.id)}handleClick(e){if(e.isTrusted)return;let o=e.target;!xo(o)||o.disabled||(this.activeid=o.id)}changeTab(e,o){let r=this.getRootNode(),n=e?r.getElementById(e):null,i=r.getElementById(o);if(!xo(i)||i.disabled||!this.contains(i))return;if(n){n.setAttribute("aria-selected","false"),xo(n)&&n.disabled&&(n.tabIndex=-1);let s=this.tabPanelMap.get(n);s&&(s.hidden=!0)}i.setAttribute("aria-selected","true");let a=this.tabPanelMap.get(i);a&&(a.hidden=!1),this.activetab=i,this.change()}constructor(){super(),this.elementInternals=this.attachInternals(),this.disabled=!1,this.orientation=Xo.horizontal,this.tabs=[],this.tabPanelMap=new WeakMap,this.change=()=>{this.$emit("change",this.activetab)},this.elementInternals.role="tablist",this.elementInternals.ariaOrientation=this.orientation??Xo.horizontal}connectedCallback(){super.connectedCallback(),this.role??="tablist",this.hasAttribute("focusgroup")||this.setAttribute("focusgroup","tablist inline block"),Xt(this,()=>{this.setTabs()},{shallow:!0})}};l([p({mode:"boolean"})],$t.prototype,"disabled",void 0);l([p],$t.prototype,"orientation",void 0);l([p],$t.prototype,"activeid",void 0);l([B],$t.prototype,"slottedTabs",void 0);l([B],$t.prototype,"tabs",void 0);var pn=class extends $t{disconnectedCallback(){this.fg?.disconnect(),super.disconnectedCallback()}tabsChanged(e,o){super.tabsChanged(e,o),this.fgItems??=new un(()=>this.tabs?.filter(r=>(r.getAttribute("aria-selected")==="true"||!r.disabled)&&!r.hidden)??[],()=>this.activetab??null),this.fg?this.fg.update():this.fg=new ii(this,this.fgItems,{definition:{behavior:"tablist",axis:void 0,memory:!1,wrap:!0}})}};pn.define(gd);var yd={email:"email",password:"password",tel:"tel",text:"text",url:"url"},xd=["date","datetime-local","email","month","number","password","search","tel","text","time","url","week"],kd=`${m.prefix}-text-input`;var Sd=v`
  ${I("block")}

  :host {
    font-family: ${F};
    font-size: ${oe};
    font-weight: ${Q};
    line-height: ${re};
    max-width: 400px;
  }
  .label {
    display: flex;
    color: ${j};
    padding-bottom: ${ct};
    flex-shrink: 0;
    padding-inline-end: ${pe};
  }

  .label[hidden],
  :host(:empty) .label {
    display: none;
  }

  .root {
    align-items: center;
    background-color: ${M};
    border: ${O} solid ${Re};
    border-bottom-color: ${Ne};
    border-radius: ${z};
    box-sizing: border-box;
    height: 32px;
    display: inline-flex;
    flex-direction: row;
    gap: ${ie};
    padding: 0 ${Te};
    position: relative;
    width: 100%;
  }

  :has(.control:user-invalid) {
    border-color: ${Mo};
  }

  .root::after {
    box-sizing: border-box;
    content: '';
    position: absolute;
    left: -1px;
    bottom: 0px;
    right: -1px;
    height: max(2px, ${z});
    border-radius: 0 0 ${z} ${z};
    border-bottom: 2px solid ${ke};
    clip-path: inset(calc(100% - 2px) 1px 0px);
    transform: scaleX(0);
    transition-property: transform;
    transition-duration: ${go};
    transition-delay: ${ot};
  }
  .control {
    width: 100%;
    height: 100%;
    box-sizing: border-box;
    color: ${j};
    border-radius: ${z};
    background: ${xe};
    font-family: ${F};
    font-weight: ${Q};
    font-size: ${oe};
    border: none;
    vertical-align: center;
  }
  .control:focus-visible {
    outline: 0;
    border: 0;
  }
  .control::placeholder {
    color: ${io};
  }
  :host ::slotted([slot='start']),
  :host ::slotted([slot='end']) {
    display: flex;
    align-items: center;
    justify-content: center;
    color: ${q};
    font-size: ${co};
  }
  :host ::slotted([slot='start']) {
    padding-right: ${ie};
  }
  :host ::slotted([slot='end']) {
    padding-left: ${ie};
    gap: ${pe};
  }
  :host(:hover) .root {
    border-color: ${et};
    border-bottom-color: ${Qe};
  }
  :host(:active) .root {
    border-color: ${Nt};
  }
  :host(:focus-within) .root {
    outline: transparent solid 2px;
    border-bottom: 0;
  }
  :host(:focus-within) .root::after {
    transform: scaleX(1);
    transition-property: transform;
    transition-duration: ${Ct};
    transition-delay: ${rt};
  }
  :host(:focus-within:active) .root:after {
    border-bottom-color: ${Cr};
  }
  :host([appearance='outline']:focus-within) .root {
    border: ${O} solid ${Re};
  }
  :host(:focus-within) .control {
    color: ${j};
  }
  :host(${P}) .root {
    background: ${xe};
    border: ${O} solid ${ue};
  }
  :host(${P}) .control::placeholder,
  :host(${P}) ::slotted([slot='start']),
  :host(${P}) ::slotted([slot='end']) {
    color: ${U};
  }
  ::selection {
    color: ${We};
    background-color: ${wr};
  }
  :host([control-size='small']) .control {
    font-size: ${X};
    font-weight: ${Q};
    line-height: ${Z};
  }
  :host([control-size='small']) .root {
    height: 24px;
    gap: ${ie};
    padding: 0 ${ge};
  }
  :host([control-size='small']) ::slotted([slot='start']),
  :host([control-size='small']) ::slotted([slot='end']) {
    font-size: ${fe};
  }
  :host([control-size='large']) .control {
    font-size: ${fe};
    font-weight: ${Q};
    line-height: ${Se};
  }
  :host([control-size='large']) .root {
    height: 40px;
    gap: ${lt};
    padding: 0 ${se};
  }
  :host([control-size='large']) ::slotted([slot='start']),
  :host([control-size='large']) ::slotted([slot='end']) {
    font-size: ${uo};
  }
  :host([appearance='underline']) .root {
    background: ${xe};
    border: 0;
    border-radius: 0;
    border-bottom: ${O} solid ${Ne};
  }
  :host([appearance='underline']:hover) .root {
    border-bottom-color: ${Qe};
  }
  :host([appearance='underline']:active) .root {
    border-bottom-color: ${Ze};
  }
  :host([appearance='underline']:focus-within) .root {
    border: 0;
    border-bottom-color: ${Ze};
  }
  :host([appearance='underline']${P}) .root {
    border-bottom-color: ${ue};
  }
  :host([appearance='filled-lighter']) .root,
  :host([appearance='filled-darker']) .root {
    border: ${O} solid ${G};
    box-shadow: ${po};
  }
  :host([appearance='filled-lighter']) .root {
    background: ${M};
  }
  :host([appearance='filled-darker']) .root {
    background: ${mt};
  }
  :host([appearance='filled-lighter']:hover) .root,
  :host([appearance='filled-darker']:hover) .root {
    border-color: ${so};
  }
  :host([appearance='filled-lighter']:active) .root,
  :host([appearance='filled-darker']:active) .root {
    border-color: ${so};
    background: ${mt};
  }
`;function zp(t={}){return $`
    <template @keydown="${(e,o)=>e.keydownHandler(o.event)}">
      <label part="label" for="control" class="label" ${K("controlLabel")}>
        <slot ${ce("defaultSlottedNodes")}></slot>
      </label>
      <div class="root" part="root">
        ${Ue(t)}
        <input
          class="control"
          part="control"
          id="control"
          @change="${(e,o)=>e.changeHandler(o.event)}"
          @input="${(e,o)=>e.inputHandler(o.event)}"
          autocomplete="${e=>e.autocomplete}"
          ?disabled="${e=>e.disabled}"
          list="${e=>e.list}"
          maxlength="${e=>e.maxlength}"
          minlength="${e=>e.minlength}"
          ?multiple="${e=>e.multiple}"
          name="${e=>e.name}"
          pattern="${e=>e.pattern}"
          placeholder="${e=>e.placeholder}"
          ?readonly="${e=>e.readOnly}"
          ?required="${e=>e.required}"
          size="${e=>e.size}"
          spellcheck="${e=>e.spellcheck}"
          type="${e=>e.type}"
          value="${e=>e.value}"
          ${K("control")}
        />
        ${dt(t)}
      </div>
    </template>
  `}var $d=zp();var wd={name:kd,registry:m.registry,shadowOptions:{delegatesFocus:!0},styles:Sd,template:$d};var Y=class extends C{constructor(){super(...arguments),this.type=yd.text,this.dirtyValue=!1,this.committedValue="",this.isUserInput=!1,this.elementInternals=this.attachInternals()}currentValueChanged(e,o){this.value=o}defaultSlottedNodesChanged(e,o){L.enqueue(()=>{this.controlLabel&&(this.controlLabel.hidden=!o?.some(r=>r.nodeType===Node.ELEMENT_NODE||r.nodeType===Node.TEXT_NODE&&!!r.textContent?.trim()))})}initialValueChanged(){this.dirtyValue||(this.value=this.initialValue)}readOnlyChanged(){this.$fastController.isConnected&&(this.elementInternals.ariaReadOnly=`${!!this.readOnly}`)}requiredChanged(e,o){this.$fastController.isConnected&&(this.elementInternals.ariaRequired=`${!!o}`)}controlChanged(e,o){L.enqueue(()=>{this.$fastController.isConnected&&this.setValidity()})}static{this.formAssociated=!0}get validity(){return this.elementInternals.validity}get validationMessage(){return this.elementInternals.validationMessage||this.control.validationMessage}get value(){return w.track(this,"value"),this.currentValue}set value(e){this.currentValue=e,this.isUserInput||(this.committedValue=e??""),this.elementInternals&&this.control&&(this.control.value=e??"",this.setFormValue(e),this.setValidity(),w.notify(this,"value"))}get willValidate(){return this.elementInternals.willValidate}get form(){return this.elementInternals.form}changeHandler(e){return this.control.value!==this.committedValue&&this.emitChange(e),!0}emitChange(e){this.committedValue=this.control.value,this.setValidity(),this.$emit("change",e,{bubbles:!0,composed:!0})}checkValidity(){return this.elementInternals.checkValidity()}clickHandler(e){return e.target===this&&this.control?.click(),!0}connectedCallback(){super.connectedCallback(),this.setFormValue(this.value),this.setValidity(),Ge(this)}formResetCallback(){this.value=this.initialValue,this.dirtyValue=!1}implicitSubmit(){if(!this.elementInternals.form)return;if(this.elementInternals.form.elements.length===1){this.elementInternals.form.requestSubmit();return}let e=[...this.elementInternals.form.elements],o=e.find(n=>n.getAttribute("type")==="submit");if(o){o.click();return}e.filter(n=>xd.includes(n.getAttribute("type")??"")).length>1||this.elementInternals.form.requestSubmit()}inputHandler(e){this.dirtyValue=!0,this.isUserInput=!0;try{this.value=this.control.value}finally{this.isUserInput=!1}return!0}keydownHandler(e){return e.key!=="Enter"||e.isComposing||e.keyCode===229||e.composedPath()[0]!==this.control||(this.control.value!==this.committedValue&&this.emitChange(),this.implicitSubmit()),!0}select(){this.control.select(),this.$emit("select")}setCustomValidity(e){this.elementInternals.setValidity({customError:!0},e),this.reportValidity()}reportValidity(){return this.elementInternals.reportValidity()}setFormValue(e,o){this.elementInternals?.setFormValue(e,e??o)}setValidity(e,o,r){if(this.elementInternals&&this.control){if(this.disabled){this.elementInternals.setValidity({});return}this.elementInternals.setValidity(e??this.control.validity,o??this.validationMessage,r??this.control)}}};l([p],Y.prototype,"autocomplete",void 0);l([p({attribute:"current-value"})],Y.prototype,"currentValue",void 0);l([B],Y.prototype,"defaultSlottedNodes",void 0);l([p],Y.prototype,"dirname",void 0);l([p({mode:"boolean"})],Y.prototype,"disabled",void 0);l([p({attribute:"form"})],Y.prototype,"formAttribute",void 0);l([p({attribute:"value",mode:"fromView"})],Y.prototype,"initialValue",void 0);l([p],Y.prototype,"list",void 0);l([p({converter:Be})],Y.prototype,"maxlength",void 0);l([p({converter:Be})],Y.prototype,"minlength",void 0);l([p({mode:"boolean"})],Y.prototype,"multiple",void 0);l([p],Y.prototype,"name",void 0);l([p],Y.prototype,"pattern",void 0);l([p],Y.prototype,"placeholder",void 0);l([p({attribute:"readonly",mode:"boolean"})],Y.prototype,"readOnly",void 0);l([p({mode:"boolean"})],Y.prototype,"required",void 0);l([p({converter:Be})],Y.prototype,"size",void 0);l([p({converter:{fromView:t=>typeof t=="string"?["true",""].includes(t.trim().toLowerCase()):t,toView:t=>t==null?null:t.toString()}})],Y.prototype,"spellcheck",void 0);l([p],Y.prototype,"type",void 0);l([B],Y.prototype,"control",void 0);l([B],Y.prototype,"controlLabel",void 0);var Yo=class extends Y{};ut(Yo,qe);Yo.define(wd);var Bd={outline:"outline",filledLighter:"filled-lighter",filledDarker:"filled-darker"},J$=[Bd.filledLighter,Bd.filledDarker];var Pd=`${m.prefix}-textarea`;var Nd=v`
  ${I("inline-block")}

  :host {
    /* typography */
    --font-size: ${oe};
    --line-height: ${re};

    /* layout */
    --padding-inline: ${Te};
    --padding-block: ${Ft};
    --min-block-size: 52px;
    --block-size: var(--min-block-size);
    --inline-size: 18rem;
    --border-width: ${O};
    --control-padding-inline: ${ie};

    /* colors */
    --color: ${j};
    --background-color: ${M};
    --border-color: ${Re};
    --border-block-end-color: ${Ne};
    --placeholder-color: ${io};
    --focus-indicator-color: ${ke};

    /* elevations */
    --box-shadow: none;

    /* others */
    --contain-size: size;
    --resize: none;

    color: var(--color);
    font-family: ${F};
    font-size: var(--font-size);
    font-weight: ${Q};
    line-height: var(--line-height);
    position: relative;
  }

  :host(:hover) {
    --border-color: ${et};
    --border-block-end-color: ${Qe};
  }

  :host(:active) {
    --border-color: ${Nt};
    --border-block-end-color: ${Ze};
  }

  :host(:focus-within) {
    outline: none;
  }

  :host([block]:not([hidden])) {
    display: block;
  }

  :host([size='small']) {
    --font-size: ${X};
    --line-height: ${Z};
    --min-block-size: 40px;
    --padding-block: ${ct};
    --padding-inline: ${ge};
    --control-padding-inline: ${ie};
  }

  :host([size='large']) {
    --font-size: ${fe};
    --line-height: ${Se};
    --min-block-size: 64px;
    --padding-block: ${tt};
    --padding-inline: ${se};
    --control-padding-inline: ${ge};
  }

  :host([resize='both']:not(${P})) {
    --resize: both;
  }

  :host([resize='horizontal']:not(${P})) {
    --resize: horizontal;
  }

  :host([resize='vertical']:not(${P})) {
    --resize: vertical;
  }

  :host([auto-resize]) {
    --block-size: auto;
    --contain-size: inline-size;
  }

  :host([appearance='filled-darker']) {
    --background-color: ${mt};
    --border-color: var(--background-color);
    --border-block-end-color: var(--border-color);
  }

  :host([appearance='filled-lighter']) {
    --border-color: var(--background-color);
    --border-block-end-color: var(--border-color);
  }

  :host([appearance='filled-darker'][display-shadow]),
  :host([appearance='filled-lighter'][display-shadow]) {
    --box-shadow: ${po};
  }

  :host(${nc}) {
    --border-color: ${Mo};
    --border-block-end-color: ${Mo};
  }

  :host(${P}) {
    --color: ${U};
    --background-color: ${xe};
    --border-color: ${ue};
    --border-block-end-color: var(--border-color);
    --box-shadow: none;
    --placeholder-color: ${U};

    cursor: no-drop;
    user-select: none;
  }

  .root {
    background-color: var(--background-color);
    border: var(--border-width) solid var(--border-color);
    border-block-end-color: var(--border-block-end-color);
    border-radius: ${z};
    box-sizing: border-box;
    box-shadow: var(--box-shadow);
    contain: paint layout style var(--contain-size);
    display: grid;
    grid-template: 1fr / 1fr;
    inline-size: var(--inline-size);
    min-block-size: var(--min-block-size);
    block-size: var(--block-size);
    overflow: hidden;
    padding: var(--padding-block) var(--padding-inline);
    position: relative;
    resize: var(--resize);
  }

  :host([block]) .root {
    inline-size: auto;
  }

  .root::after {
    border-bottom: 2px solid var(--focus-indicator-color);
    border-radius: 0 0 ${z} ${z};
    box-sizing: border-box;
    clip-path: inset(calc(100% - 2px) 1px 0px);
    content: '';
    height: max(2px, ${z});
    inset: auto -1px 0;
    position: absolute;
    transform: scaleX(0);
    transition-delay: ${ot};
    transition-duration: ${go};
    transition-property: transform;
  }

  :host(:focus-within) .root::after {
    transform: scaleX(1);
    transition-property: transform;
    transition-duration: ${Ct};
    transition-delay: ${rt};
  }

  :host([readonly]) .root::after,
  :host(${P}) .root::after {
    content: none;
  }

  label {
    color: var(--color);
    display: flex;
    inline-size: fit-content;
    padding-block-end: ${ct};
    padding-inline-end: ${pe};
  }

  :host(:empty) label,
  label[hidden] {
    display: none;
  }

  .auto-sizer,
  .control {
    box-sizing: border-box;
    font: inherit;
    grid-column: 1 / -1;
    grid-row: 1 / -1;
    letter-space: inherit;
    padding: 0 var(--control-padding-inline);
  }

  .auto-sizer {
    display: none;
    padding-block-end: 2px; /* avoid scroll bar in Firefox */
    pointer-events: none;
    visibility: hidden;
    white-space: pre-wrap;
  }

  :host([auto-resize]) .auto-sizer {
    display: block;
  }

  .control {
    appearance: none;
    background-color: transparent;
    border: 0;
    color: inherit;
    field-sizing: content;
    max-block-size: 100%;
    outline: 0;
    overflow: auto;
    resize: none;
    text-align: inherit;
  }

  .control:disabled {
    cursor: inherit;
  }

  .control::placeholder {
    color: var(--placeholder-color);
  }

  ::selection {
    color: ${We};
    background-color: ${wr};
  }

  @media (forced-colors: active) {
    :host {
      --border-color: FieldText;
      --border-block-end-color: FieldText;
      --focus-indicator-color: Highlight;
      --placeholder-color: FieldText;
    }

    :host(:hover),
    :host(:active),
    :host(:focus-within) {
      --border-color: Highlight;
      --border-block-end-color: Highlight;
    }

    :host(${P}) {
      --color: GrayText;
      --border-color: GrayText;
      --border-block-end-color: GrayText;
      --placeholder-color: GrayText;
    }
  }
`;function Ep(){return $`
    <template>
      <label ${K("labelEl")} for="control" part="label">
        <slot name="label" ${ce("labelSlottedNodes")}></slot>
      </label>
      <div class="root" part="root" ${K("rootEl")}>
        <textarea
          ${K("controlEl")}
          id="control"
          class="control"
          part="control"
          ?required="${t=>t.required}"
          ?disabled="${t=>t.disabled}"
          ?readonly="${t=>t.readOnly}"
          spellcheck="${t=>t.spellcheck}"
          autocomplete="${t=>t.autocomplete}"
          maxlength="${t=>t.maxLength}"
          minlength="${t=>t.minLength}"
          placeholder="${t=>t.placeholder}"
          @change="${t=>t.handleControlChange()}"
          @select="${t=>t.handleControlSelect()}"
          @input="${t=>t.handleControlInput()}"
        ></textarea>
      </div>
      <div hidden>
        <slot ${ce("defaultSlottedNodes")}></slot>
      </div>
    </template>
  `}var Fd=Ep();var Cd={name:Pd,registry:m.registry,shadowOptions:{delegatesFocus:!0},styles:Nd,template:Fd};var Ad=t=>t.nodeType!==Node.TEXT_NODE||!!t.nodeValue?.trim().length;var de=class extends C{static{this.formAssociated=!0}controlElChanged(){this.controlEl.spellcheck=this.spellcheck,this.controlElAttrObserver=new MutationObserver(()=>{this.setValidity()}),this.controlElAttrObserver.observe(this.controlEl,{attributes:!0,attributeFilter:["disabled","required","readonly","maxlength","minlength"]}),this.controlEl.addEventListener("input",()=>this.userInteracted=!0,{once:!0})}defaultSlottedNodesChanged(){L.enqueue(()=>{let e=this.getContent();this.defaultValue=e,this.value=e})}labelSlottedNodesChanged(){this.filteredLabelSlottedNodes=this.labelSlottedNodes.filter(Ad),this.labelEl&&(this.labelEl.hidden=!this.filteredLabelSlottedNodes.length),this.filteredLabelSlottedNodes.forEach(e=>{e.toggleAttribute("disabled",this.disabled),e.required=this.required})}autoResizeChanged(){this.maybeCreateAutoSizerEl(),E(this.elementInternals,"auto-resize",this.autoResize)}disabledChanged(){this.setDisabledSideEffect(this.disabled)}get form(){return this.elementInternals.form}get labels(){return this.elementInternals.labels}readOnlyChanged(){this.elementInternals&&(this.elementInternals.ariaReadOnly=`${!!this.readOnly}`,this.setValidity())}requiredChanged(){this.elementInternals.ariaRequired=`${!!this.required}`,this.filteredLabelSlottedNodes?.length&&this.filteredLabelSlottedNodes.forEach(e=>e.required=this.required)}get textLength(){return this.controlEl.textLength}get type(){return"textarea"}get validity(){return this.elementInternals.validity}get validationMessage(){return this.elementInternals.validationMessage||this.controlEl.validationMessage}get willValidate(){return this.elementInternals.willValidate}get defaultValue(){return this.controlEl?.defaultValue??this.preConnectControlEl.defaultValue}set defaultValue(e){let o=this.controlEl??this.preConnectControlEl;o.defaultValue=e,this.controlEl&&!this.userInteracted&&(this.controlEl.value=e)}get value(){return this.controlEl?.value??this.preConnectControlEl.value}set value(e){let o=this.controlEl??this.preConnectControlEl;o.value=e,this.setFormValue(e),this.setValidity()}constructor(){super(),this.elementInternals=this.attachInternals(),this.filteredLabelSlottedNodes=[],this.labelSlottedNodes=[],this.userInteracted=!1,this.preConnectControlEl=document.createElement("textarea"),this.autoResize=!1,this.disabled=!1,this.readOnly=!1,this.required=!1,this.spellcheck=!1}connectedCallback(){super.connectedCallback(),requestAnimationFrame(()=>{if(!this.$fastController.isConnected)return;let e=this.preConnectControlEl,o=this.getContent();this.defaultValue=o||e?.defaultValue||"",this.value=e?.value||this.defaultValue,this.setFormValue(this.value),this.setValidity(),this.preConnectControlEl=null,this.maybeCreateAutoSizerEl(),Ge(this)})}disconnectedCallback(){super.disconnectedCallback(),this.autoSizerObserver?.disconnect(),this.controlElAttrObserver?.disconnect()}formResetCallback(){this.value=this.defaultValue}formDisabledCallback(e){this.setDisabledSideEffect(e),this.setValidity()}setFormValue(e,o){this.elementInternals.setFormValue(e,e??o)}checkValidity(){return this.elementInternals.checkValidity()}reportValidity(){return this.elementInternals.reportValidity()}setCustomValidity(e){this.elementInternals?.setValidity({customError:!!e},e?e.toString():void 0),this.reportValidity()}setValidity(e,o,r){this.elementInternals&&(this.disabled||this.readOnly?this.elementInternals.setValidity({}):this.elementInternals.setValidity(e??this.controlEl?.validity,o??this.controlEl?.validationMessage,r??this.controlEl),this.userInteracted&&this.toggleUserValidityState())}select(){this.controlEl.select()}getContent(){return this.defaultSlottedNodes?.map(e=>{switch(e.nodeType){case Node.ELEMENT_NODE:return e.outerHTML;case Node.TEXT_NODE:return e.textContent.trim();default:return""}}).join("")||""}setDisabledSideEffect(e){this.elementInternals.ariaDisabled=`${e}`,this.controlEl&&(this.controlEl.disabled=e),this.filteredLabelSlottedNodes?.length&&this.filteredLabelSlottedNodes.forEach(o=>o.toggleAttribute("disabled",this.disabled))}toggleUserValidityState(){E(this.elementInternals,"user-invalid",!this.validity.valid),E(this.elementInternals,"user-valid",this.validity.valid)}maybeCreateAutoSizerEl(){if(!CSS.supports("field-sizing: content")){if(!this.autoResize){this.autoSizerEl?.remove(),this.autoSizerObserver?.disconnect();return}this.autoSizerEl||(this.autoSizerEl=document.createElement("div"),this.autoSizerEl.classList.add("auto-sizer"),this.autoSizerEl.ariaHidden="true"),this.rootEl?.prepend(this.autoSizerEl),this.autoSizerObserver||(this.autoSizerObserver=new ResizeObserver((e,o)=>{let r=window.getComputedStyle(this).writingMode.startsWith("horizontal")?"height":"width";this.style.getPropertyValue(r)!==""&&(this.autoSizerEl?.remove(),o.disconnect())})),this.autoSizerObserver.observe(this)}}handleControlInput(){this.autoResize&&this.autoSizerEl&&(this.autoSizerEl.textContent=this.value+" "),this.setFormValue(this.value),this.setValidity()}handleControlChange(){this.toggleUserValidityState(),this.$emit("change")}handleControlSelect(){this.$emit("select")}};l([B],de.prototype,"controlEl",void 0);l([B],de.prototype,"defaultSlottedNodes",void 0);l([B],de.prototype,"labelSlottedNodes",void 0);l([p],de.prototype,"autocomplete",void 0);l([p({attribute:"auto-resize",mode:"boolean"})],de.prototype,"autoResize",void 0);l([p({attribute:"dirname"})],de.prototype,"dirName",void 0);l([p({mode:"boolean"})],de.prototype,"disabled",void 0);l([p({attribute:"form"})],de.prototype,"initialForm",void 0);l([p({attribute:"maxlength",converter:Be})],de.prototype,"maxLength",void 0);l([p({attribute:"minlength",converter:Be})],de.prototype,"minLength",void 0);l([p],de.prototype,"name",void 0);l([p],de.prototype,"placeholder",void 0);l([p({attribute:"readonly",mode:"boolean"})],de.prototype,"readOnly",void 0);l([p({mode:"boolean"})],de.prototype,"required",void 0);l([p({converter:{fromView:t=>typeof t=="string"?["true",""].includes(t.trim().toLowerCase()):t,toView:t=>t==null?null:t.toString()}})],de.prototype,"spellcheck",void 0);var Ko=class extends de{labelSlottedNodesChanged(){super.labelSlottedNodesChanged(),this.labelSlottedNodes.forEach(e=>{this.size?e.setAttribute("size",this.size):e.removeAttribute("size")})}handleChange(e,o){o==="size"&&this.labelSlottedNodes.forEach(r=>{this.size?r.setAttribute("size",this.size):r.removeAttribute("size")})}connectedCallback(){super.connectedCallback(),w.getNotifier(this).subscribe(this,"size")}disconnectedCallback(){super.disconnectedCallback(),w.getNotifier(this).unsubscribe(this,"size")}};l([p],Ko.prototype,"size",void 0);Ko.define(Cd);var Td=`${m.prefix}-tooltip`;var Id=v`
  ${I("inline-flex")}

  :host(:not(:popover-open)) {
    display: none;
  }

  :host {
    --position-area: block-start;
    --position-try-options: flip-block;
    --block-offset: ${ct};
    --inline-offset: ${pe};
    background: ${M};
    border-radius: ${z};
    border: 1px solid ${G};
    box-sizing: border-box;
    color: ${j};
    display: inline-flex;
    filter: drop-shadow(0 0 2px ${Ha}) drop-shadow(0 4px 8px ${Da});
    font-family: ${F};
    font-size: ${X};
    inset: unset;
    line-height: ${Z};
    margin: unset; /* Remove browser default for [popover] */
    max-width: 240px;
    overflow: visible;
    padding: 4px ${Te} 6px;
    position: absolute;
    position-area: var(--position-area);
    position-try-fallbacks: var(--position-try-options);
    width: auto;
    z-index: 1;
  }

  @supports (inset-area: block-start) {
    :host {
      inset-area: var(--position-area);
      position-try-fallbacks: var(--position-try-options);
    }
  }

  :host(:is([positioning^='above'], [positioning^='below'], :not([positioning]))) {
    margin-block: var(--block-offset);
  }

  :host(:is([positioning^='before'], [positioning^='after'])) {
    margin-inline: var(--inline-offset);
    --position-try-options: flip-inline;
  }

  :host([positioning='above-start']) {
    --position-area: block-start span-inline-end;
  }
  :host([positioning='above']) {
    --position-area: block-start;
  }
  :host([positioning='above-end']) {
    --position-area: block-start span-inline-start;
  }
  :host([positioning='below-start']) {
    --position-area: block-end span-inline-end;
  }
  :host([positioning='below']) {
    --position-area: block-end;
  }
  :host([positioning='below-end']) {
    --position-area: block-end span-inline-start;
  }
  :host([positioning='before-top']) {
    --position-area: inline-start span-block-end;
  }
  :host([positioning='before']) {
    --position-area: inline-start;
  }
  :host([positioning='before-bottom']) {
    --position-area: inline-start span-block-start;
  }
  :host([positioning='after-top']) {
    --position-area: inline-end span-block-end;
  }
  :host([positioning='after']) {
    --position-area: inline-end;
  }
  :host([positioning='after-bottom']) {
    --position-area: inline-end span-block-start;
  }
`;var zd=$`
  <template>
    <slot></slot>
  </template>
`;var Ed={name:Td,registry:m.registry,styles:Id,template:zd};var Et=class extends C{positioningChanged(){this.setFallbackStyles()}get anchorElement(){let e=this.getRootNode();return(e instanceof ShadowRoot?e:document).getElementById(this.anchor??"")}constructor(){super(),this.elementInternals=this.attachInternals(),this.id=Ie("tooltip-"),this.defaultDelay=250,this.anchor="",this.anchorPositioningStyleElement=null,this.mouseenterAnchorHandler=()=>this.showTooltip(this.delay),this.mouseleaveAnchorHandler=()=>this.hideTooltip(this.delay),this.focusAnchorHandler=()=>this.showTooltip(0),this.blurAnchorHandler=()=>this.hideTooltip(0),this.anchorPositioningReady=!1,this.elementInternals.role="tooltip"}connectedCallback(){if(super.connectedCallback(),this.popover??="auto",this.ariaHidden??="true",!this.anchorElement)return;let e=this.anchorElement.style.anchorName||`--${this.anchor}`,o=this.anchorElement.getAttribute("aria-describedby");if(this.anchorElement.setAttribute("aria-describedby",o?`${o} ${this.id}`:this.id),this.anchorElement.addEventListener("focus",this.focusAnchorHandler),this.anchorElement.addEventListener("blur",this.blurAnchorHandler),this.anchorElement.addEventListener("mouseenter",this.mouseenterAnchorHandler),this.anchorElement.addEventListener("mouseleave",this.mouseleaveAnchorHandler),mo){Ll||(this.anchorElement.style.anchorName=e,this.style.positionAnchor=e);return}L.enqueue(()=>this.setFallbackStyles())}disconnectedCallback(){if(this.anchorElement?.removeEventListener("focus",this.focusAnchorHandler),this.anchorElement?.removeEventListener("blur",this.blurAnchorHandler),this.anchorElement?.removeEventListener("mouseenter",this.mouseenterAnchorHandler),this.anchorElement?.removeEventListener("mouseleave",this.mouseleaveAnchorHandler),this.anchorElement){let o=(this.anchorElement.getAttribute("aria-describedby")??"").trim().split(/\s+/).filter(r=>r!==this.id);o.length?this.anchorElement.setAttribute("aria-describedby",o.join(" ")):this.anchorElement.removeAttribute("aria-describedby")}super.disconnectedCallback()}showTooltip(e=this.defaultDelay){if(!this.anchorPositioningReady){this.setFallbackStyles().then(()=>{this.showTooltip(e)});return}setTimeout(()=>{this.setAttribute("aria-hidden","false"),this.showPopover()},e)}hideTooltip(e=this.defaultDelay){setTimeout(()=>{if(this.matches(":hover")||this.anchorElement?.matches(":hover")){this.hideTooltip(e);return}this.setAttribute("aria-hidden","true"),this.hidePopover()},e)}async setFallbackStyles(){if(mo){this.anchorPositioningReady=!0;return}if(!this.anchorElement)return;let e=this.anchorElement.style.anchorName||`--${this.anchor}`;this.anchorPositioningStyleElement||(this.anchorPositioningStyleElement=document.createElement("style"),document.head.append(this.anchorPositioningStyleElement));let[o,r]=this.positioning?.split("-")??[];r||((o==="above"||o==="below")&&(r="centerX"),(o==="before"||o==="after")&&(r="centerY"));let n={above:"bottom: anchor(top);",below:"top: anchor(bottom);",before:"right: anchor(left);",after:"left: anchor(right);"},i=n[o]??n.above,a={start:"left: anchor(left);",end:"right: anchor(right);",top:"top: anchor(top);",bottom:"bottom: anchor(bottom);",centerX:"left: anchor(center); translate: -50% 0;",centerY:"top: anchor(center); translate: 0 -50%;"},s=a[r]??a.centerX;this.anchorPositioningStyleElement.textContent=`
      #${this.anchor} {
        anchor-name: ${e};
      }
      #${this.id} {
        inset: unset;
        position-anchor: ${e};
        position: fixed;
        ${i}
        ${s}
      }
    `,window.CSS_ANCHOR_POLYFILL&&(await window.CSS_ANCHOR_POLYFILL({elements:[this.anchorPositioningStyleElement]}),this.anchorPositioningReady=!0)}};l([p],Et.prototype,"id",void 0);l([p({converter:Be})],Et.prototype,"delay",void 0);l([p],Et.prototype,"positioning",void 0);l([p],Et.prototype,"anchor",void 0);Et.define(Ed);var Od="A module may call only the portal's /api/ paths.";function Hd(t,e){if(typeof t!="string"||!t.startsWith("/api/")||t.includes("\\"))throw new Error(Od);let o=new URL(e),r=new URL("./api/",o),n=new URL(`.${t}`,o);if(n.origin!==o.origin||!n.pathname.startsWith(r.pathname))throw new Error(Od);return n}var Dd="http://www.w3.org/2000/svg";function b(t,e,...o){let r=document.createElement(t);for(let[i,a]of Object.entries(e??{}))a==null||a===!1||(i==="dataset"?Object.assign(r.dataset,a):i.startsWith("on")&&typeof a=="function"?r.addEventListener(i.slice(2),a):r.setAttribute(i,a===!0?"":String(a)));let n=i=>{Array.isArray(i)?i.forEach(n):i!=null&&i!==!1&&r.append(i)};return o.forEach(n),r}var Md={storageStack:[["path",{fill:"#1654a7",stroke:"none",d:"M1 5 10 1l9 4v10l-9 4-9-4z"}],["path",{fill:"#2999df",stroke:"none",d:"M1 5l9 4v10l-9-4z"}],["path",{fill:"#75e3ef",stroke:"none",d:"M1 5l9-4 9 4-9 4z"}],["path",{stroke:"#fff","stroke-width":".8",d:"M1 10l9 4 9-4M4 9l2 .9M4 14l2 .9"}]],refresh:[["path",{d:"M16 8a6.3 6.3 0 1 0-.3 5M16 3.5V8h-4.5"}]],columns:[["rect",{x:2.5,y:3.5,width:15,height:13,rx:1.5}],["path",{d:"M7.5 4v12m5-12v12"}]],move:[["path",{d:"M10 4H3v12h7M7 10h10m-4-4 4 4-4 4"}]],storage:[["ellipse",{cx:10,cy:5,rx:6.5,ry:2.75}],["path",{d:"M3.5 5v10a6.5 2.75 0 0 0 13 0V5M3.5 10a6.5 2.75 0 0 0 13 0"}]],mail:[["rect",{x:2.5,y:4.5,width:15,height:11,rx:2}],["path",{d:"M3.2 6.2 10 11l6.8-4.8"}]],search:[["circle",{cx:8.5,cy:8.5,r:5}],["path",{d:"M12.3 12.3 17 17"}]],dismiss:[["path",{d:"M5 5l10 10M15 5 5 15"}]],back:[["path",{d:"M11.5 4 5.5 10l6 6M6 10h9.5"}]],trash:[["path",{d:"M4 6h12M8 6V4h4v2M5.5 6l.7 10h7.6l.7-10M8.5 9v4.5M11.5 9v4.5"}]],resource:[["path",{d:"M10 2.5 16.5 6v8L10 17.5 3.5 14V6zM3.7 6.1 10 9.8l6.3-3.7M10 9.8v7.5"}]],person:[["circle",{cx:10,cy:6.5,r:3}],["path",{d:"M4 16.5c.5-3 3-4.5 6-4.5s5.5 1.5 6 4.5"}]],group:[["circle",{cx:7.5,cy:7,r:2.5}],["circle",{cx:13.5,cy:7.5,r:2}],["path",{d:"M2.5 15.5c.4-2.5 2.4-3.8 5-3.8s4.6 1.3 5 3.8M13 11.8c2.2-.2 4 .9 4.5 3.2"}]],key:[["circle",{cx:6.5,cy:10,r:3.5}],["path",{d:"M10 10h7.5M15 10v3M17.5 10v2"}]],secret:[["rect",{x:4,y:9,width:12,height:8,rx:1.5}],["path",{d:"M7 9V6.5a3 3 0 0 1 6 0V9"}]],certificate:[["rect",{x:3,y:3.5,width:14,height:10,rx:1.5}],["path",{d:"M6.5 7h7M6.5 10h4M12.5 13.5 12 17l1.5-1 1.5 1-.5-3.5"}]],vault:[["rect",{x:3,y:3.5,width:14,height:13,rx:2}],["circle",{cx:10,cy:10,r:2.5}],["path",{d:"M10 7.5V6M10 14v-1.5"}]],tag:[["path",{d:"M3.5 3.5H10l6.5 6.5-6.5 6.5L3.5 10zM7 7h.01"}]],warning:[["path",{d:"M10 3 17.5 16.5h-15zM10 8v4M10 14.3h.01"}]],dot:[["circle",{cx:10,cy:10,r:3}]]};function hn(t,{size:e=20}={}){let o=document.createElementNS(Dd,"svg");for(let[r,n]of Object.entries({viewBox:"0 0 20 20",width:e,height:e,"aria-hidden":"true",focusable:"false"}))o.setAttribute(r,String(n));for(let[r,n]of Md[t]??Md.dot){let i=document.createElementNS(Dd,r);for(let[a,s]of Object.entries(n))i.setAttribute(a,String(s));o.append(i)}return b("span",{class:"ext-icon","aria-hidden":"true"},o)}function fn(t,e,o,r={}){return b("fluent-button",{appearance:"subtle",...r,role:"button","icon-only":!0,"aria-label":e,title:e,onclick:o},hn(t))}function Rd(t,e,o={}){return b("fluent-button",{appearance:"secondary",...o,role:"button",onclick:e},t)}function ai(t,e){t.id||(t.id=Yt("ext-anchor"));let o=b("fluent-tooltip",{anchor:t.id},e),r=o.showPopover.bind(o);return o.showPopover=(...n)=>{o.isConnected&&r(...n)},o}function Op(t,e){let o=()=>{let n=t.shadowRoot?.querySelector("input, textarea");if(!n)return!1;let i=b("span",{id:"ext-description",hidden:!0},e);return t.shadowRoot.append(i),n.setAttribute("aria-describedby",i.id),!0};if(o()||!t.shadowRoot)return;let r=new MutationObserver(()=>{o()&&r.disconnect()});r.observe(t.shadowRoot,{childList:!0})}function Ld({label:t,description:e,control:o}){o.id||(o.id=Yt("ext-control"));let r=o.localName,n=r==="fluent-text-input"||r==="fluent-textarea",i=o;return r==="fluent-text-input"?o.prepend(t):r==="fluent-textarea"?o.prepend(b("span",{slot:"label"},t)):r==="fluent-checkbox"||r==="fluent-switch"?i=b("div",{class:"ext-check"},o,b("label",{for:o.id},t)):(o.setAttribute("slot","input"),i=b("fluent-field",{"label-position":"above"},b("label",{slot:"label",for:o.id},t),o)),e&&n&&Op(o,e),b("div",{class:"ext-field"},i,e?ai(o,e):null)}function _d({title:t,text:e,children:o}){return b("fieldset",{class:"ext-group"},b("legend",null,t),e?b("p",{class:"ext-group-text"},e):null,o)}function Vd({caption:t,columns:e,rows:o,empty:r}){if(!o.length)return b("div",{class:"ext-empty"},b("p",{class:"ext-empty-title"},r?.title??"Nothing to show"),r?.text?b("p",null,r.text):null);let n=(i,a)=>{let s=a[i.key];return b(i.rowHeader?"th":"td",i.rowHeader?{scope:"row"}:null,s instanceof Node?s:String(s??""))};return b("div",{class:"ext-table-wrap",role:"region","aria-label":t,tabindex:0},b("table",{class:"ext-table"},b("caption",null,t),b("thead",null,b("tr",null,e.map(i=>b("th",{scope:"col"},i.label)))),b("tbody",null,o.map(i=>b("tr",null,e.map(a=>n(a,i)))))))}function jd(t){if(t==null||t==="")return"";let e=new Date(t);return Number.isNaN(e.getTime())?String(t):e.toLocaleString(void 0,{year:"numeric",month:"short",day:"numeric",hour:"numeric",minute:"2-digit"})}var Hp=0,Yt=t=>`${t}-${++Hp}`;var si="data-extension-hidden",Dp="aside[role='note'], [data-extension-notice], [data-extension-page]",li=" \xB7 Azure Double";function ci(t,e,o){let r=new URLSearchParams({provider:t,id:e});for(let[n,i]of o)r.append(n,i);return`#page?${r}`}function Mp(t){try{t()}catch(e){console.warn("A page listener failed.",e)}}function Wd({registry:t,loadModule:e,contextFor:o,router:r}){let n=document.querySelector("nav.rail"),i=document.querySelector("main"),a={arrived(){}};if(!n||!i)return a;let s=new Map;for(let h of t.providers){let S=t.pages.filter(D=>D.provider===h.provider);if(S.length===0)continue;let A=S.map(D=>{let W=`./index.html${ci(D.provider,D.id,[])}`,J=b("fluent-link",{role:"link","aria-label":D.title,href:W},D.title);return s.set(`${D.provider}/${D.id}`,J),J});n.append(b("div",{class:"ext-rail-group",role:"group","aria-label":h.title},b("p",null,h.title),A))}let u=null,d=null,c=!1;function y(){if(u)return;let h=[...i.children].filter(A=>!A.matches(Dp));for(let A of h)A.setAttribute(si,"");let S=n.querySelector("[aria-current]");S?.removeAttribute("aria-current"),u={hidden:h,current:S,title:document.title}}function x(){if(u){for(let h of u.hidden)h.removeAttribute(si);u.current?.setAttribute("aria-current","page"),document.title=u.title,u=null}}function N(){if(!d)return;let{section:h,cleanup:S}=d;d=null,h.remove();for(let A of s.values())A.removeAttribute("aria-current");try{S?.()}catch(A){console.warn("A page's cleanup failed.",A)}}function g({key:h,title:S,summary:A,moved:D}){let W=b("h1",{tabindex:"-1"},S),J=b("div",{class:"ext-page-body"}),ve=b("section",{class:"ext-page",dataset:{extensionPage:h}},W,b("p",{class:"ext-page-summary"},A),J),ye=i.querySelector(`:scope > [${si}]`);return ye?ye.before(ve):i.append(ve),document.title=`${S}${li}`,D&&W.focus(),{section:ve,body:J}}async function k(h,S,A){let D=`${h.provider}/${h.id}`,{section:W,body:J}=g({key:D,title:h.title,summary:h.summary,moved:A}),ve=new Set,ye=S,_e={key:D,section:W,cleanup:null,update(H){ye=H;for(let Ve of[...ve])Mp(Ve)}};d=_e,s.get(D)?.setAttribute("aria-current","page");let Jo=Object.freeze({id:h.id,title:h.title,setHeader({name:H,type:Ve,art:Kt}){if(d!==_e)return;let Ht=W.querySelector("h1"),Qo=W.querySelector(".ext-page-summary"),Dt=W.querySelector(".resource-crumbs"),ui=()=>b("span",{"aria-hidden":"true"},"\u203A"),Kd=b("nav",{class:"resource-crumbs","aria-label":"Breadcrumb"},b("a",{href:"./index.html"},"Home"),ui(),H?[b("a",{href:ci(h.provider,h.id,[])},h.title),ui()]:null,b("span",{"aria-current":"page"},H||h.title));Dt?.remove(),Ht.before(Kd),Ht.classList.add("resource-heading"),Ht.replaceChildren(Kt,H||h.title),Qo.textContent=H?Ve:h.summary,document.title=H?`${H} \xB7 ${h.title}${li}`:`${h.title}${li}`,Dt&&Ht.focus()},get params(){return ye},set(H,{replace:Ve=!1}={}){if(d!==_e)return;let Kt=new URLSearchParams(ye);for(let[Qo,Dt]of Object.entries(H))Dt===""||Dt===null||Dt===void 0?Kt.delete(Qo):Kt.set(Qo,String(Dt));ye=Kt;let Ht=ci(h.provider,h.id,Kt);Ve?r.replace(Ht):r.navigate(Ht)},listen(H){return ve.add(H),()=>ve.delete(H)}});try{let H=await e(h);if(d!==_e)return;if(typeof H.mount!="function")throw new Error("The module exports no mount function.");let Ve=await H.mount(J,o(h,{page:Jo}));if(d!==_e){typeof Ve=="function"&&Ve();return}_e.cleanup=typeof Ve=="function"?Ve:null}catch(H){if(console.warn(`The page ${D} could not load.`,H),d!==_e)return;J.replaceChildren(b("fluent-message-bar",{intent:"error",layout:"multiline",role:"alert"},b("strong",null,`${h.title} could not load`),b("p",{class:"ext-page-error"},"The service's page did not start. The rest of the portal is not affected. Choose another entry in the navigation, or reload this page.")))}}function T(h){let{section:S,body:A}=g({key:"unavailable",title:"This page isn't available",summary:"The address points to a page that no installed service adds. The service that adds this page isn't installed, or it no longer offers the page.",moved:h});A.append(b("p",null,b("a",{href:"./index.html"},"Go to the overview"))),d={key:null,section:S,cleanup:null,update(){}}}return r.listen("page",h=>{if(!h){N(),x();return}let S=h.params.get("provider")??"",A=h.params.get("id")??"",D=new URLSearchParams;for(let[J,ve]of h.params)J!=="provider"&&J!=="id"&&D.append(J,ve);let W=t.pages.find(J=>J.provider===S&&J.id===A);if(W&&d?.key===`${S}/${A}`){d.update(D);return}N(),y(),W?k(W,D,c):T(c)}),{arrived(){c=!0}}}var Rp=/^[a-z][a-z0-9-]*$/,Lp=/^[a-z][a-z0-9-]*$/,_p=/^[A-Za-z0-9][A-Za-z0-9._-]*$/,Ot=t=>t!==null&&typeof t=="object"&&!Array.isArray(t),be=t=>typeof t=="string"?t.trim():"";function Vp(t,e){let o=`./extensions/${t}/`;return typeof e!="string"||!e.startsWith(o)?!1:e.slice(o.length).split("/").every(n=>n!==".."&&n!=="."&&_p.test(n))}function jp(t){return typeof t=="string"&&(t.endsWith(".js")||t.endsWith(".mjs"))}function Wp(t){return t===void 0||t==="all"?"all":Array.isArray(t)&&t.length>0&&t.every(e=>be(e))?t.map(e=>be(e).toLowerCase()):null}function qp(t){return(Ot(t)&&Array.isArray(t.refused)?t.refused:[]).filter(o=>Ot(o)&&typeof o.provider=="string"&&typeof o.problem=="string").map(o=>({provider:o.provider,problem:o.problem}))}function di(t){let e=[],o=[],r=[],n=[],i=[],a=[],s=Ot(t)&&Array.isArray(t.extensions)?t.extensions:[],u=new Set;for(let d of s){let c=Ot(d)?d.provider:void 0;if(typeof c!="string"||!Rp.test(c)){e.push(`An extension has no valid provider name: ${JSON.stringify(c)}.`);continue}if(u.has(c)){e.push(`The provider ${c} is listed twice; the first listing applies.`);continue}u.add(c),o.push({provider:c,title:be(d.title)||c,summary:be(d.summary)});let y=new Set,x=(g,k,T)=>{let h=`${c} ${g} ${JSON.stringify(T)}`;return typeof T!="string"||!Lp.test(T)?(e.push(`The ${h} needs an id of lowercase letters, digits, and hyphens.`),!1):Vp(c,k.module)?jp(k.module)?y.has(`${g}/${T}`)?(e.push(`The ${h} is declared twice; the first declaration applies.`),!1):(y.add(`${g}/${T}`),!0):(e.push(`The ${h} names a module that is not a script ending in .js or .mjs: ${JSON.stringify(k.module)}.`),!1):(e.push(`The ${h} names a module outside its provider's folder: ${JSON.stringify(k.module)}.`),!1)};[d.headerAction,...Array.isArray(d.headerActions)?d.headerActions:[]].filter(g=>g!==void 0).forEach((g,k)=>{if(Ot(g)){if(k>0||r.some(T=>T.provider===c)){e.push(`The provider ${c} declares more than one header action; only the first applies.`);return}if(!be(g.label)){e.push(`The ${c} header action ${JSON.stringify(g.id)} needs a label.`);return}x("header action",g,g.id)&&r.push({provider:c,id:g.id,label:be(g.label),module:g.module})}});for(let g of Array.isArray(d.blades)?d.blades:[]){if(!Ot(g))continue;let k=Wp(g.appliesTo);if(k===null){e.push(`The ${c} blade ${JSON.stringify(g.id)} needs appliesTo "all" or a list of resource types.`);continue}if(!be(g.title)){e.push(`The ${c} blade ${JSON.stringify(g.id)} needs a title.`);continue}x("blade",g,g.id)&&n.push({provider:c,id:g.id,title:be(g.title),summary:be(g.summary),appliesTo:k,module:g.module})}for(let g of Array.isArray(d.pages)?d.pages:[])if(Ot(g)){if(!be(g.title)){e.push(`The ${c} page ${JSON.stringify(g.id)} needs a title.`);continue}if(!be(g.summary)){e.push(`The ${c} page ${JSON.stringify(g.id)} needs a summary.`);continue}x("page",g,g.id)&&i.push({provider:c,id:g.id,title:be(g.title),summary:be(g.summary),module:g.module})}for(let g of Array.isArray(d.search)?d.search:[])if(Ot(g)){if(!be(g.scope)){e.push(`The ${c} search provider ${JSON.stringify(g.id)} needs a scope.`);continue}x("search provider",g,g.id)&&a.push({provider:c,id:g.id,scope:be(g.scope),label:be(g.label)||be(g.scope),module:g.module})}}return{problems:e,refused:qp(t),providers:o,headerActions:r,blades:n,pages:i,searchProviders:a,bladesFor(d){let c=typeof d=="string"?d.toLowerCase():"",y=n.filter(N=>N.appliesTo==="all"),x=n.filter(N=>N.appliesTo!=="all"&&N.appliesTo.includes(c));return[...y,...x]}}}var qd="Each tab comes from a service installed in this Azure Double. Tabs that apply to every resource come first, and tabs that apply only to this type of resource follow.";function Ud({registry:t,loadModule:e,contextFor:o,overlay:r,router:n}){let i=null,a=null,s=null,u=null,d=null,c=!1,y=null,x=0;function N(){x+=1;try{y?.()}catch(h){console.warn("A blade's dispose function failed.",h)}y=null}function g(){if(i)return;a=b("h2",{slot:"title",class:"ext-panel-title"}),s=b("p",{class:"ext-type"}),u=b("div",{class:"ext-panel"});let h=fn("dismiss","Close",()=>i.hide(),{slot:"close"});i=b("fluent-drawer",{type:"modal",position:"end","data-surface":"resource"},b("fluent-drawer-body",{},a,h,s,u)),i.addEventListener("toggle",S=>{c=(S.detail?.newState??S.newState)==="open",!c&&(N(),d=null,n.clear("resource"))}),r(i)}async function k(h,S,A,D){N();let W=x;A.replaceChildren(b("p",{class:"ext-loading",role:"status"},b("fluent-spinner",{size:"tiny"}),` Loading ${S.title}\u2026`)),D.textContent=S.summary;try{let J=await e(S);if(typeof J.mount!="function")throw new Error("The module exports no mount function.");if(W!==x)return;let ve=b("div",{class:"ext-blade","data-blade-root":`${S.provider}/${S.id}`});A.replaceChildren(ve);let ye=await J.mount(ve,o(S,{resource:h,close:()=>i.hide()}));if(W!==x){typeof ye=="function"&&ye();return}y=typeof ye=="function"?ye:null}catch(J){if(W!==x)return;console.warn(`The blade ${S.provider}/${S.id} could not load.`,J),A.replaceChildren(b("fluent-message-bar",{intent:"error",role:"alert"},`${S.title} could not load. Close the panel and open it again to retry.`))}}function T(h,S){let A=t.bladesFor(h.type);if(a.textContent=h.name,s.textContent=h.type||"Resource",i.setAttribute("aria-label",h.name),i.dialog?.setAttribute("aria-label",h.name),A.length===0){u.replaceChildren(b("p",{class:"ext-lede"},qd),b("div",{class:"ext-empty"},b("p",{class:"ext-empty-title"},"No installed service adds a view for this resource type"),b("p",{},"Install a service that manages this type of resource, and its tabs appear here.")));return}let D=A.find(H=>`${H.provider}/${H.id}`===S)??A[0],W=new Map(A.map(H=>[H,Yt("ext-tab")])),J=Yt("ext-tabpanel"),ve=b("p",{class:"ext-blade-summary"}),ye=b("div",{class:"ext-blade-region"}),_e=b("fluent-tablist",{"aria-label":`Views of ${h.name}`,activeid:W.get(D)},A.map(H=>b("fluent-tab",{id:W.get(H),"aria-controls":J},H.title)));_e.addEventListener("change",()=>{let H=A.find(Ve=>W.get(Ve)===_e.activeid);H&&(Jo.setAttribute("aria-labelledby",_e.activeid),n.replace(`#resource?${new URLSearchParams({id:h.id,type:h.type,name:h.name,blade:`${H.provider}/${H.id}`})}`),k(h,H,ye,ve))});let Jo=b("div",{role:"tabpanel",id:J,"aria-labelledby":W.get(D),class:"ext-tabpanel"},ve,ye);u.replaceChildren(b("p",{class:"ext-lede"},qd),_e,Jo),k(h,D,ye,ve)}return{open(h){let S=h.params.get("id");if(!S){i&&d&&i.hide(),n.clear("resource");return}let A=h.params.get("type")??"",D=h.params.get("name")||S.split("/").filter(Boolean).at(-1)||S,W={id:S,type:A,name:D};g(),N(),d=W,T(W,h.params.get("blade")),c||i.show()},close(){i&&d&&i.hide()}}}function Up(t){try{return decodeURIComponent(t)}catch{return t}}function Gd(t){let e=t.startsWith("#")?t.slice(1):t;if(!e)return null;let o=e.indexOf("?"),r=o<0?e:e.slice(0,o),n=new URLSearchParams(o<0?"":e.slice(o+1)),[i,...a]=r.split("/").map(Up);return i?{route:i,parts:a,params:n}:null}function Xd(t=window){let e=new Map,o=null,r=null,n=(a,s)=>{for(let u of[...e.get(a)??[]])try{u(s)}catch(d){console.warn(`A listener for the route ${a} failed.`,d)}},i=()=>{let a=Gd(t.location.hash);if(r=null,a&&!e.get(a.route)?.size){r=a;return}let s=o;o=a,s&&(!o||o.route!==s.route)&&n(s.route,null),o&&n(o.route,o)};return{start(){t.addEventListener("hashchange",i),i()},listen(a,s){if(e.has(a)||e.set(a,new Set),e.get(a).add(s),r?.route===a)i();else if(o?.route===a)try{s(o)}catch(u){console.warn(`A listener for the route ${a} failed.`,u)}return()=>e.get(a)?.delete(s)},navigate(a){let s=a.startsWith("#")?a:`#${a}`;t.location.hash===s?i():t.location.hash=s},clear(a){o?.route===a&&(t.history.replaceState(null,"",t.location.pathname+t.location.search),o=null,r=null,n(a,null))},replace(a){let s=a.startsWith("#")?a:`#${a}`;t.history.replaceState(null,"",t.location.pathname+t.location.search+s),o=Gd(s),r=null},get current(){return o}}}var Gp="./api/portal/extensions",Xp=Object.freeze({h:b,icon:hn,iconButton:fn,button:Rd,tooltip:ai,field:Ld,group:_d,table:Vd,formatTime:jd,uniqueId:Yt});function Yp(){let t=new URL("./extensions/host.css",document.baseURI).href;[...document.styleSheets].some(e=>e.href===t)||document.head.append(b("link",{rel:"stylesheet",href:t}))}async function Kp(){try{let t=await fetch(new URL(Gp,document.baseURI),{headers:{Accept:"application/json"}});return!t.ok||!(t.headers.get("content-type")??"").includes("json")?{extensions:[]}:await t.json()}catch{return{extensions:[]}}}function Jp({provider:t,problem:e}){let o=`${t}: `;return b("li",{},b("code",{},t),": ",e.startsWith(o)?e.slice(o.length):e)}function Qp(t){let e=t.refused,o=document.querySelector("main");if(!o||e.length===0)return;let r=e.length,n=b("fluent-message-bar",{intent:"warning",layout:"multiline",role:"status","data-extension-notice":"refused"},b("span",{slot:"icon"},hn("warning")),b("div",{class:"ext-refused"},b("strong",{class:"ext-refused-title"},`${r} ${r===1?"service":"services"} could not add to the portal`),b("p",{class:"ext-refused-explain"},"The other services and the portal are not affected. Each line below says what to correct in that service's portal declaration."),b("ul",{class:"ext-refused-list"},e.map(Jp)))),i=o.querySelector(":scope > aside[role='note']");i?i.after(n):o.prepend(n)}async function Zp(){let t=document.querySelector("header");if(!t)return{registry:di(null),settled:Promise.resolve()};Yp();let e=di(await Kp());for(let k of e.problems)console.warn(`Portal extensions: ${k}`);Qp(e);let o=Xd(),r=b("div",{class:"ext-overlays"}),n=b("div",{id:"ext-live",class:"ext-visually-hidden",role:"status","aria-live":"polite"});document.body.append(r,n);let i=k=>{n.textContent="",queueMicrotask(()=>{n.textContent=k})},a=new Map;function s(k){let T=new URL(k.module,document.baseURI);if(T.origin!==location.origin)return Promise.reject(new Error("A module must come from the portal's own origin."));if(!a.has(T.href)){let h=import(T.href);h.catch(()=>a.delete(T.href)),a.set(T.href,h)}return a.get(T.href)}let u=Object.freeze({fetch(k,T){return fetch(Hd(k,document.baseURI),T)}}),d=new Set(["resource","page"]),c=k=>{if(d.has(k))throw new Error(`The route ${k} is the portal's own.`);return k},y=(k,T={})=>Object.freeze({provider:k.provider,api:u,ui:Xp,announce:i,navigate:h=>o.navigate(h),routes:Object.freeze({listen:(h,S)=>o.listen(c(h),S),clear:h=>o.clear(c(h))}),overlay:h=>(r.append(h),()=>h.remove()),...T}),x=Ud({registry:e,loadModule:s,contextFor:y,overlay:k=>r.append(k),router:o});o.listen("resource",k=>k?x.open(k):x.close());let N=Wd({registry:e,loadModule:s,contextFor:y,router:o}),g=[];if(e.headerActions.length>0){let k=b("div",{class:"ext-header-tools"});t.append(k);for(let T of e.headerActions){let h=b("div",{class:"ext-slot",dataset:{extensionSlot:`${T.provider}/${T.id}`}});k.append(h),g.push((async()=>{try{let S=await s(T);if(typeof S.mount!="function")throw new Error("The module exports no mount function.");await S.mount(h,y(T))}catch(S){console.warn(`The header action ${T.provider}/${T.id} could not load.`,S),h.setAttribute("role","status"),h.replaceChildren(b("span",{class:"ext-unavailable",title:String(S?.message??S)},`${T.label} is unavailable`))}})())}}return o.start(),N.arrived(),{registry:e,router:o,settled:Promise.all(g),openResource({id:k,type:T="",name:h=""}){o.navigate(`#resource?${new URLSearchParams({id:k,type:T,name:h})}`)}}}var gn={started:void 0,ready:void 0,registry:void 0,openResource:void 0};window.portalExtensions=gn;var Yd=Zp().then(t=>(Object.assign(gn,{registry:t.registry,openResource:t.openResource}),t));gn.started=Yd.then(()=>{});gn.ready=Yd.then(t=>t.settled).then(()=>{});})();
