(()=>{var b=Object.freeze({prefix:"fluent",shadowRootMode:"open",registry:globalThis.customElements});var Ir={darkRed:"dark-red",cranberry:"cranberry",red:"red",pumpkin:"pumpkin",peach:"peach",marigold:"marigold",gold:"gold",brass:"brass",brown:"brown",forest:"forest",seafoam:"seafoam",darkGreen:"dark-green",lightTeal:"light-teal",teal:"teal",steel:"steel",blue:"blue",royalBlue:"royal-blue",cornflower:"cornflower",navy:"navy",lavender:"lavender",purple:"purple",grape:"grape",lilac:"lilac",pink:"pink",magenta:"magenta",plum:"plum",beige:"beige",mink:"mink",platinum:"platinum",anchor:"anchor"},Or={neutral:"neutral",brand:"brand",colorful:"colorful",...Ir};var An=`${b.prefix}-avatar`;var Ye=class{constructor(e,o,r=!1){this.evaluate=e,this.policy=o,this.isVolatile=r}};var z;(function(t){t[t.needsArrayObservation=1101]="needsArrayObservation",t[t.onlySetDOMPolicyOnce=1201]="onlySetDOMPolicyOnce",t[t.bindingInnerHTMLRequiresTrustedTypes=1202]="bindingInnerHTMLRequiresTrustedTypes",t[t.twoWayBindingRequiresObservables=1203]="twoWayBindingRequiresObservables",t[t.hostBindingWithoutHost=1204]="hostBindingWithoutHost",t[t.unsupportedBindingBehavior=1205]="unsupportedBindingBehavior",t[t.directCallToHTMLTagNotAllowed=1206]="directCallToHTMLTagNotAllowed",t[t.onlySetTemplatePolicyOnce=1207]="onlySetTemplatePolicyOnce",t[t.cannotSetTemplatePolicyAfterCompilation=1208]="cannotSetTemplatePolicyAfterCompilation",t[t.blockedByDOMPolicy=1209]="blockedByDOMPolicy",t[t.invalidHydrationAttributeMarker=1210]="invalidHydrationAttributeMarker",t[t.duplicateRenderInstruction=1211]="duplicateRenderInstruction",t[t.missingElementDefinition=1401]="missingElementDefinition",t[t.noRegistrationForContext=1501]="noRegistrationForContext",t[t.noFactoryForResolver=1502]="noFactoryForResolver",t[t.invalidResolverStrategy=1503]="invalidResolverStrategy",t[t.cannotAutoregisterDependency=1504]="cannotAutoregisterDependency",t[t.cannotResolveKey=1505]="cannotResolveKey",t[t.cannotConstructNativeFunction=1506]="cannotConstructNativeFunction",t[t.cannotJITRegisterNonConstructor=1507]="cannotJITRegisterNonConstructor",t[t.cannotJITRegisterIntrinsic=1508]="cannotJITRegisterIntrinsic",t[t.cannotJITRegisterInterface=1509]="cannotJITRegisterInterface",t[t.invalidResolver=1510]="invalidResolver",t[t.invalidKey=1511]="invalidKey",t[t.noDefaultResolver=1512]="noDefaultResolver",t[t.cyclicDependency=1513]="cyclicDependency",t[t.connectUpdateRequiresController=1514]="connectUpdateRequiresController"})(z||(z={}));var $e=t=>typeof t=="function",J=t=>typeof t=="string",Cn=()=>{};var Bc=Object.create(null),L={warn(t,e){},error(t,e){return new Error(`Error ${t}`)},addMessages(t){Object.assign(Bc,t)}};var Tn=Object.freeze([]);function yt(){let t=new Map;return Object.freeze({register(e){return t.has(e.type)?!1:(t.set(e.type,e),!0)},getByType(e){return t.get(e)},getForInstance(e){if(e!=null)return t.get(e.constructor)}})}function go(){let t=new WeakMap;return function(e){let o=t.get(e);if(o===void 0){let r=Reflect.getPrototypeOf(e);for(;o===void 0&&r!==null;)o=t.get(r),r=Reflect.getPrototypeOf(r);o=o===void 0?[]:o.slice(0),t.set(e,o)}return o}}function oe(t){t.prototype.toJSON=Cn}var mo=class extends Ye{createObserver(){return this}bind(e){return this.evaluate(e.source,e.context)}};oe(mo);function bo(t,e){return new mo(t,e)}var kt=class{constructor(e,o){this.sub1=void 0,this.sub2=void 0,this.spillover=void 0,this.subject=e,this.sub1=o}has(e){return this.spillover===void 0?this.sub1===e||this.sub2===e:this.spillover.indexOf(e)!==-1}subscribe(e){let o=this.spillover;if(o===void 0){if(this.has(e))return;if(this.sub1===void 0){this.sub1=e;return}if(this.sub2===void 0){this.sub2=e;return}this.spillover=[this.sub1,this.sub2,e],this.sub1=void 0,this.sub2=void 0}else o.indexOf(e)===-1&&o.push(e)}unsubscribe(e){let o=this.spillover;if(o===void 0)this.sub1===e?this.sub1=void 0:this.sub2===e&&(this.sub2=void 0);else{let r=o.indexOf(e);r!==-1&&o.splice(r,1)}}notify(e){let o=this.spillover,r=this.subject;if(o===void 0){let n=this.sub1,i=this.sub2;n!==void 0&&n.handleChange(r,e),i!==void 0&&i.handleChange(r,e)}else for(let n=0,i=o.length;n<i;++n)o[n].handleChange(r,e)}},St=class{constructor(e){this.subscribers={},this.subjectSubscribers=null,this.subject=e}notify(e){var o,r;(o=this.subscribers[e])===null||o===void 0||o.notify(e),(r=this.subjectSubscribers)===null||r===void 0||r.notify(e)}subscribe(e,o){var r,n;let i;o?i=(r=this.subscribers[o])!==null&&r!==void 0?r:this.subscribers[o]=new kt(this.subject):i=(n=this.subjectSubscribers)!==null&&n!==void 0?n:this.subjectSubscribers=new kt(this.subject),i.subscribe(e)}unsubscribe(e,o){var r,n;o?(r=this.subscribers[o])===null||r===void 0||r.unsubscribe(e):(n=this.subjectSubscribers)===null||n===void 0||n.unsubscribe(e)}};var Pe=[],zr=[],wc=globalThis.requestAnimationFrame,Dr=!0;function $c(){if(zr.length)throw zr.shift()}function Pc(t){try{t.call()}catch(e){if(Dr)zr.push(e),setTimeout($c,0);else throw Pe.length=0,e}}function Er(){let e=0;for(;e<Pe.length;)if(Pc(Pe[e]),e++,e>1024){for(let o=0,r=Pe.length-e;o<r;o++)Pe[o]=Pe[o+e];Pe.length-=e,e=0}Pe.length=0}function In(t){Pe.push(t),Pe.length<2&&(Dr?wc(Er):Er())}var E=Object.freeze({enqueue:In,next:()=>new Promise(In),process:Er,setMode:t=>Dr=t});var Je=Object.freeze({unknown:void 0,coupled:1}),S=(()=>{let t=E.enqueue,e=/(:|&&|\|\||if|\?\.)/,o=new WeakMap,r,n=d=>{throw L.error(z.needsArrayObservation)};function i(d){var c;let f=(c=d.$fastController)!==null&&c!==void 0?c:o.get(d);return f===void 0&&(Array.isArray(d)?f=n(d):o.set(d,f=new St(d))),f}let a=go();class s{constructor(c){this.name=c,this.field=`_${c}`,this.callback=`${c}Changed`}getValue(c){return r!==void 0&&r.watch(c,this.name),c[this.field]}setValue(c,f){let x=this.field,h=c[x];if(h!==f){c[x]=f;let m=c[this.callback];$e(m)&&m.call(c,h,f),i(c).notify(this.name)}}}class l extends kt{constructor(c,f,x=!1){super(c,f),this.expression=c,this.isVolatileBinding=x,this.needsRefresh=!0,this.needsQueue=!0,this.isAsync=!0,this.first=this,this.last=null,this.propertySource=void 0,this.propertyName=void 0,this.notifier=void 0,this.next=void 0}setMode(c){this.isAsync=this.needsQueue=c}bind(c){let f=this.observe(c.source,c.context);return!c.isBound&&this.requiresUnbind(c)&&c.onUnbind(this),f}requiresUnbind(c){return c.sourceLifetime!==Je.coupled||this.first!==this.last||this.first.propertySource!==c.source}unbind(c){this.dispose()}observe(c,f){this.needsRefresh&&this.last!==null&&this.dispose();let x=r;r=this.needsRefresh?this:void 0,this.needsRefresh=this.isVolatileBinding;let h;try{h=this.expression(c,f)}finally{r=x}return h}disconnect(){this.dispose()}dispose(){if(this.last!==null){let c=this.first;for(;c!==void 0;)c.notifier.unsubscribe(this,c.propertyName),c=c.next;this.last=null,this.needsRefresh=this.needsQueue=this.isAsync}}watch(c,f){let x=this.last,h=i(c),m=x===null?this.first:{};if(m.propertySource=c,m.propertyName=f,m.notifier=h,h.subscribe(this,f),x!==null){if(!this.needsRefresh){let y;r=void 0,y=x.propertySource[x.propertyName],r=this,c===y&&(this.needsRefresh=!0)}x.next=m}this.last=m}handleChange(){this.needsQueue?(this.needsQueue=!1,t(this)):this.isAsync||this.call()}call(){this.last!==null&&(this.needsQueue=this.isAsync,this.notify(this))}*records(){let c=this.first;for(;c!==void 0;)yield c,c=c.next}}return oe(l),Object.freeze({setArrayObserverFactory(d){n=d},getNotifier:i,track(d,c){r&&r.watch(d,c)},trackVolatile(){r&&(r.needsRefresh=!0)},notify(d,c){i(d).notify(c)},defineProperty(d,c){J(c)&&(c=new s(c)),a(d).push(c),Reflect.defineProperty(d,c.name,{enumerable:!0,get(){return c.getValue(this)},set(f){c.setValue(this,f)}})},getAccessors:a,binding(d,c,f=this.isVolatileBinding(d)){return new l(d,c,f)},isVolatileBinding(d){return e.test(d.toString())}})})();function P(t,e){S.defineProperty(t,e)}var On=(()=>{let t=null;return{get(){return t},set(e){t=e}}})(),ze=Object.freeze({default:{index:0,length:0,get event(){return ze.getEvent()},eventDetail(){return this.event.detail},eventTarget(){return this.event.target}},getEvent(){return On.get()},setEvent(t){On.set(t)}});var Rr=class extends Ye{createObserver(e){return S.binding(this.evaluate,e,this.isVolatile)}};function vo(t,e,o=S.isVolatileBinding(t)){return new Rr(t,e,o)}var C=Object.freeze({none:0,attribute:1,booleanAttribute:2,property:3,content:4,tokenList:5,event:6});var Fc=/^[\u0000-\u0020\u007F]+|[\u0000-\u0020\u007F]+$/g,Nc=/[\u0000-\u0020\u007F]+/g,Ac=/^(?:javascript|vbscript|data):/;function Hr(t){return t.replace(Fc,"")}function Cc(t){try{return decodeURIComponent(t)}catch{return t}}function Tc(t){let e=Hr(t);for(let o=0;o<3;++o){let r=Cc(e);if(r===e)break;e=Hr(r)}return e=e.replace(Nc,"").toLowerCase(),Ac.test(e)}function Ic(t){let e=Hr(t);return Tc(e)?"":e}function Ee(t,e,o,r){return(n,i,a,...s)=>{a!=null&&(a=Ic(`${a}`)),r(n,i,a,...s)}}function p(t,e,o,r){throw L.error(z.blockedByDOMPolicy,{aspectName:o,tagName:t??"text"})}var Oc={"a.href":Ee,"area.href":Ee,"embed.src":p,"form.action":Ee,"frame.src":Ee,"iframe.src":Ee,"iframe.srcdoc":p,"link.href":p,"object.data":p,"script.src":p,"script.text":p},zc={"button.formaction":Ee,"input.formaction":Ee,"object.codebase":p},Ec={"button.formAction":Ee,"input.formAction":Ee,"object.codeBase":p,"script.innerText":p,"script.textContent":p,"style.innerText":p,"style.textContent":p};function Dc(t,e,o){var r;let n=e===C.attribute?zc:e===C.property?Ec:void 0;if(n){let i=`${t}.${o}`;return(r=n[i])!==null&&r!==void 0?r:Oc[i]}}var Rc={onabort:p,onauxclick:p,onbeforeinput:p,onbeforematch:p,onblur:p,oncancel:p,oncanplay:p,oncanplaythrough:p,onchange:p,onclick:p,onclose:p,oncontextlost:p,oncontextmenu:p,oncontextrestored:p,oncopy:p,oncuechange:p,oncut:p,ondblclick:p,ondrag:p,ondragend:p,ondragenter:p,ondragleave:p,ondragover:p,ondragstart:p,ondrop:p,ondurationchange:p,onemptied:p,onended:p,onerror:p,onfocus:p,onformdata:p,oninput:p,oninvalid:p,onkeydown:p,onkeypress:p,onkeyup:p,onload:p,onloadeddata:p,onloadedmetadata:p,onloadstart:p,onmousedown:p,onmouseenter:p,onmouseleave:p,onmousemove:p,onmouseout:p,onmouseover:p,onmouseup:p,onpaste:p,onpause:p,onplay:p,onplaying:p,onprogress:p,onratechange:p,onreset:p,onresize:p,onscroll:p,onsecuritypolicyviolation:p,onseeked:p,onseeking:p,onselect:p,onslotchange:p,onstalled:p,onsubmit:p,onsuspend:p,ontimeupdate:p,ontoggle:p,onvolumechange:p,onwaiting:p,onwebkitanimationend:p,onwebkitanimationiteration:p,onwebkitanimationstart:p,onwebkittransitionend:p,onwheel:p};function Hc(t,e){if(t===C.property&&e==="innerHTML")return p;if(t===C.attribute||t===C.property||t===C.event)return Rc[e]}function zn(t,e,o,r){var n;let i=(n=Dc((t??"").toLowerCase(),e,o))!==null&&n!==void 0?n:Hc(e,o);return i?i(t,e,o,r):r}var En=t=>t,Mc=globalThis.trustedTypes?globalThis.trustedTypes.createPolicy("fast-html",{createHTML:En}):{createHTML:En},Dn=Object.freeze({createHTML(t){return Mc.createHTML(t)},protect:zn}),Mr=Dn,De=Object.freeze({get policy(){return Mr},setPolicy(t){if(Mr!==Dn)throw L.error(z.onlySetDOMPolicyOnce);Mr=t},setAttribute(t,e,o){o==null?t.removeAttribute(e):t.setAttribute(e,o)},setBooleanAttribute(t,e,o){o?t.setAttribute(e,""):t.removeAttribute(e)}});var Lr="boolean",Rn="reflect",Bt=Object.freeze({locate:go()}),Mn={toView(t){return t?"":null},fromView(t){return!!t}};function Hn(t){if(t==null)return null;let e=t*1;return isNaN(e)?null:e}var wt={toView(t){let e=Hn(t);return e&&e.toString()},fromView:Hn},Wt=class t{constructor(e,o,r=o.toLowerCase(),n=Rn,i){this.guards=new Set,this.Owner=e,this.name=o,this.attribute=r,this.mode=n,this.converter=i,this.fieldName=`_${o}`,this.callbackName=`${o}Changed`,this.hasCallback=this.callbackName in e.prototype,n===Lr&&i===void 0&&(this.converter=Mn)}setValue(e,o){let r=e[this.fieldName],n=this.converter;n!==void 0&&(o=n.fromView(o)),r!==o&&(e[this.fieldName]=o,this.tryReflectToAttribute(e),this.hasCallback&&e[this.callbackName](r,o),e.$fastController.notify(this.name))}getValue(e){return S.track(e,this.name),e[this.fieldName]}onAttributeChangedCallback(e,o){this.guards.has(e)||(this.guards.add(e),this.mode===Lr?this.setValue(e,o!==null):this.setValue(e,o),this.guards.delete(e))}tryReflectToAttribute(e){let o=this.mode,r=this.guards;r.has(e)||o==="fromView"||E.enqueue(()=>{r.add(e);let n=e[this.fieldName];switch(o){case Rn:{let i=this.converter;De.setAttribute(e,this.attribute,i!==void 0?i.toView(n):n);break}case Lr:De.setBooleanAttribute(e,this.attribute,n);break}r.delete(e)})}static collect(e,...o){let r=[];o.push(Bt.locate(e));for(let n=0,i=o.length;n<i;++n){let a=o[n];if(a!==void 0)for(let s=0,l=a.length;s<l;++s){let d=a[s];J(d)?r.push(new t(e,d)):r.push(new t(e,d.property,d.attribute,d.mode,d.converter))}}return r}};function g(t,e){let o;function r(n,i){arguments.length>1&&(o.property=i),Bt.locate(n.constructor).push(o)}if(arguments.length>1){o={},r(t,e);return}return o=t===void 0?{}:t,r}var _r;function Ln(t){return t.reduce((e,o)=>(o instanceof re?e.push(...Ln(o.styles)):e.push(o),e),[])}var re=class t{get strategy(){return this._strategy===null&&(_r||t.setDefaultStrategy(t.supportsAdoptedStyleSheets?Lc():jc()),this.withStrategy(_r)),this._strategy}constructor(e){this.styles=e,this.targets=new WeakSet,this._strategy=null}addStylesTo(e){this.strategy.addStylesTo(e),this.targets.add(e)}removeStylesFrom(e){this.strategy.removeStylesFrom(e),this.targets.delete(e)}isAttachedTo(e){return this.targets.has(e)}withStrategy(e){return this._strategy=new e(Ln(this.styles)),this}static setDefaultStrategy(e){_r=e}static normalize(e){return e===void 0?void 0:Array.isArray(e)?new t(e):e instanceof t?e:new t([e])}};re.supportsAdoptedStyleSheets=Array.isArray(document.adoptedStyleSheets)&&"replace"in CSSStyleSheet.prototype;function Lc(){let t=new Map;return class{constructor(o){this.sheets=o.map(r=>{if(r instanceof CSSStyleSheet)return r;let n=t.get(r);return n===void 0&&(n=new CSSStyleSheet,n.replaceSync(r),t.set(r,n)),n})}addStylesTo(o){let r=o;r.adoptedStyleSheets=[...r.adoptedStyleSheets,...this.sheets]}removeStylesFrom(o){let r=o;r.adoptedStyleSheets=r.adoptedStyleSheets.filter(n=>this.sheets.indexOf(n)===-1)}}}var _c=0;function jc(){return class{constructor(e){this.styles=e,this.styleClass=`fast-${++_c}`}addStylesTo(e){let o=e===document?document.body:e;for(let r=0;r<this.styles.length;r++){let n=document.createElement("style");n.innerHTML=this.styles[r],n.className=this.styleClass,o.append(n)}}removeStylesFrom(e){let o=e===document?document.body:e,r=o.querySelectorAll(`.${this.styleClass}`);for(let n=0,i=r.length;n<i;++n)o.removeChild(r[n])}}}var jr={define(t,e,o,r,n){r.define(t,e,o)}};var Vc={},_n=new WeakMap,Vr=yt(),xo=new WeakMap,jn=new WeakMap,$t=Object.freeze({register(t){if(!Vr.register(t))return!1;let e=Wn(t.registry);return Object.prototype.hasOwnProperty.call(e,t.name)||S.defineProperty(e,t.name),e[t.name]=t.type,!0},getByType:Vr.getByType,getForInstance:Vr.getForInstance,whenRegistered:Wc});function Wn(t=customElements){if(t===customElements)return Vc;let e=_n.get(t);return e||(e={},_n.set(t,e)),e}function Vn(t){return t===void 0?void 0:$t.getByType(t)}function Wc(t,e=customElements){let o=Wn(e);Object.prototype.hasOwnProperty.call(o,t)||S.defineProperty(o,t);let r=Vn(o[t]);return r!==void 0?Promise.resolve(r):new Promise(n=>{let i=S.getNotifier(o),a={handleChange:()=>{let s=Vn(o[t]);s!==void 0&&(i.unsubscribe(a,t),n(s))}};i.subscribe(a,t)})}function Gn(t,e){if(jn.has(e))return!1;let o=xo.get(t),r=o===void 0;o===void 0&&(o=new Set,xo.set(t,o));let n=new WeakRef(e);return o.add(n),jn.set(e,n),r}function Un(t,e){let o=xo.get(t);if(o!==void 0){xo.delete(t);for(let r of o){let n=r.deref();n!==void 0&&e(n)}}}var Xn={mode:"open"},qn={},Kn=new Set,ko=new WeakMap,yo=new WeakMap,at=new WeakMap,Yn=new WeakMap,Gc=new WeakMap;function Uc(t){return $e(t)}function Xc(t){return typeof t?.then=="function"}function Jn(t,e){if(yo.delete(t),t.template===void 0&&e!==void 0&&(t.template=e),t.template!==void 0)return at.delete(t),ko.delete(t),t.template}function Wr(t,e=t.registry,o){if(!o?.length)return;let r=t,n=Yn.get(r);if(!n?.has(e)){n===void 0&&(n=new WeakSet,Yn.set(r,n)),n.add(e);for(let i of o)i(t)}}function So(t){var e;return(e=Gc.get(t))!==null&&e!==void 0?e:null}function Gr(t){if(t.template!==void 0)return at.delete(t),t.template;let e=yo.get(t);if(e)return e;let o=ko.get(t);if(!o)return;at.delete(t);let r;try{r=o(t)}catch(n){throw at.set(t,n),n}if(Xc(r)){let n=Promise.resolve(r).then(i=>Jn(t,i)).catch(i=>{throw yo.delete(t),at.set(t,i),i});return yo.set(t,n),n}return Jn(t,r)}function qc(t,e){let o=t;if(e===void 0){at.delete(o);return}at.set(o,e)}var ve=class t{get isDefined(){return this.platformDefined}constructor(e,o=e.definition){var r;this.platformDefined=!1,J(o)&&(o={name:o}),this.type=e,this.name=o.name,this.registry=(r=o.registry)!==null&&r!==void 0?r:customElements,Uc(o.template)?ko.set(this,o.template):this.template=o.template;let n=e.prototype,i=Wt.collect(e,o.attributes),a=new Array(i.length),s={},l={};for(let d=0,c=i.length;d<c;++d){let f=i[d];a[d]=f.attribute,s[f.name]=f,l[f.attribute]=f,S.defineProperty(n,f)}Reflect.defineProperty(e,"observedAttributes",{value:a,enumerable:!0}),this.attributes=i,this.propertyLookup=s,this.attributeLookup=l,this.shadowOptions=o.shadowOptions===void 0?Xn:o.shadowOptions===null?void 0:Object.assign(Object.assign({},Xn),o.shadowOptions),this.elementOptions=o.elementOptions===void 0?qn:Object.assign(Object.assign({},qn),o.elementOptions),this.styles=re.normalize(o.styles),this.schema=o.schema,$t.register(this)}define(e=this.registry,o){let r=this.type;if(!e.get(this.name)){if(Wr(this,e,o),this.template===void 0&&ko.has(this))return Promise.resolve().then(()=>Gr(this)).then(i=>{if(i!==void 0&&!e.get(this.name)){let a=this.platformDefined;this.platformDefined=!0,jr.define(this.name,r,this.elementOptions,e,a)}}).catch(i=>{qc(this,i),S.notify(this,"template")}),this;let n=this.platformDefined;this.platformDefined=!0,jr.define(this.name,r,this.elementOptions,e,n)}return this}static compose(e,o){let r=Kn.has(e)||$t.getByType(e)?new t(class extends e{},o):new t(e,o);return Promise.resolve(r)}static registerBaseType(e){Kn.add(e)}};ve.getByType=$t.getByType;ve.getForInstance=$t.getForInstance;S.defineProperty(ve.prototype,"template");var Kc={bubbles:!0,composed:!0,cancelable:!0},Ur="isConnected",ei=new WeakMap,Xr=Symbol("fast-late-attribute-observer");function Bo(t){var e,o;return(o=(e=t.shadowRoot)!==null&&e!==void 0?e:ei.get(t))!==null&&o!==void 0?o:null}var Qn,ne;(function(t){t[t.connecting=0]="connecting",t[t.connected=1]="connected",t[t.disconnecting=2]="disconnecting",t[t.disconnected=3]="disconnected"})(ne||(ne={}));var Qe=class t{get isConnected(){return S.track(this,Ur),this.stage===ne.connected}get context(){var e,o;return(o=(e=this.view)===null||e===void 0?void 0:e.context)!==null&&o!==void 0?o:ze.default}get isBound(){var e,o;return(o=(e=this.view)===null||e===void 0?void 0:e.isBound)!==null&&o!==void 0?o:!1}get sourceLifetime(){var e;return(e=this.view)===null||e===void 0?void 0:e.sourceLifetime}get template(){var e;if(this._template===null){let o=this.definition;this.source.resolveTemplate?this._template=this.source.resolveTemplate():o.template&&(this._template=(e=o.template)!==null&&e!==void 0?e:null)}return this._template}set template(e){this._template!==e&&(this._template=e,this.needsInitialization||this.renderTemplate(e))}get shadowOptions(){return this._shadowRootOptions}set shadowOptions(e){if(this._shadowRootOptions===void 0&&e!==void 0){this._shadowRootOptions=e;let o=this.source.shadowRoot;o?this.hasExistingShadowRoot=!0:(o=this.source.attachShadow(e),e.mode==="closed"&&ei.set(this.source,o))}}get mainStyles(){var e;if(this._mainStyles===null){let o=this.definition;this.source.resolveStyles?this._mainStyles=this.source.resolveStyles():o.styles&&(this._mainStyles=(e=o.styles)!==null&&e!==void 0?e:null)}return this._mainStyles}set mainStyles(e){this._mainStyles!==e&&(this._mainStyles!==null&&this.removeStyles(this._mainStyles),this._mainStyles=e,this.needsInitialization||this.addStyles(e))}constructor(e,o){this.boundObservables=null,this.needsInitialization=!0,this.hasExistingShadowRoot=!1,this.isPrerendered=new Promise(i=>{this._resolvePrerendered=i}),this.isHydrated=new Promise(i=>{this._resolveHydrated=i}),this._template=null,this.stage=ne.disconnected,this.guardBehaviorConnection=!1,this.behaviors=null,this.behaviorsConnected=!1,this._mainStyles=null,this.$fastController=this,this.view=null,this._notifier=new St(e),this.source=e,this.definition=o,this.shadowOptions=o.shadowOptions;let r=Reflect.getPrototypeOf(e),n=r===null?[]:S.getAccessors(r);if(n.length>0){let i=this.boundObservables=Object.create(null);for(let a=0,s=n.length;a<s;++a){let l=n[a].name,d=e[l];d!==void 0&&(delete e[l],i[l]=d)}Object.keys(i).length===0&&(this.boundObservables=null)}this.captureBoundObservables()}get subject(){return this._notifier.subject}notify(e){this._notifier.notify(e)}subscribe(e,o){this._notifier.subscribe(e,o)}unsubscribe(e,o){this._notifier.unsubscribe(e,o)}onUnbind(e){var o;(o=this.view)===null||o===void 0||o.onUnbind(e)}addBehavior(e){var o,r;let n=(o=this.behaviors)!==null&&o!==void 0?o:this.behaviors=new Map,i=(r=n.get(e))!==null&&r!==void 0?r:0;i===0?(n.set(e,1),e.addedCallback&&e.addedCallback(this),e.connectedCallback&&!this.guardBehaviorConnection&&(this.stage===ne.connected||this.stage===ne.connecting)&&e.connectedCallback(this)):n.set(e,i+1)}removeBehavior(e,o=!1){let r=this.behaviors;if(r===null)return;let n=r.get(e);n!==void 0&&(n===1||o?(r.delete(e),e.disconnectedCallback&&this.stage!==ne.disconnected&&e.disconnectedCallback(this),e.removedCallback&&e.removedCallback(this)):r.set(e,n-1))}addStyles(e){var o;if(!e)return;let r=this.source;e instanceof HTMLElement?((o=Bo(r))!==null&&o!==void 0?o:this.source).append(e):e.isAttachedTo(r)||e.addStylesTo(r)}removeStyles(e){var o;if(!e)return;let r=this.source;e instanceof HTMLElement?((o=Bo(r))!==null&&o!==void 0?o:r).removeChild(e):e.isAttachedTo(r)&&e.removeStylesFrom(r)}connect(){this.stage===ne.disconnected&&(this.stage=ne.connecting,this.captureBoundObservables(),this.syncLateAttributes(),this.observeLateAttributes(),this.bindObservables(),this.connectBehaviors(),this.needsInitialization?(this.renderTemplate(this.template),this.addStyles(this.mainStyles),this.needsInitialization=!1):this.view!==null&&this.view.bind(this.source),this.stage=ne.connected,S.notify(this,Ur))}bindObservables(){if(this.boundObservables!==null){let e=this.source,o=this.boundObservables,r=Object.keys(o);for(let n=0,i=r.length;n<i;++n){let a=r[n];e[a]=o[a]}this.boundObservables=null}}captureBoundObservables(){let e=this.source,o=Object.getOwnPropertyNames(e),r=i=>{let a=Reflect.getPrototypeOf(e);for(;a!==null;){let s=Reflect.getOwnPropertyDescriptor(a,i);if(s?.get||s?.set)return!0;a=Reflect.getPrototypeOf(a)}return!1},n=this.boundObservables;for(let i=0,a=o.length;i<a;++i){let l=o[i];if(!r(l))continue;let d=e[l];if(d===void 0){delete e[l];continue}delete e[l],(n??(n=this.boundObservables=Object.create(null)))[l]=d}}syncLateAttributes(){let e=So(this.definition);if(e!==null)for(let o of Object.keys(e))this.source.hasAttribute(o)&&this.onAttributeChangedCallback(o,null,this.source.getAttribute(o))}observeLateAttributes(){let e=So(this.definition);if(e===null)return;let o=this.source;o[Xr]===void 0&&(o[Xr]=new MutationObserver(r=>{let n=o.$fastController,i=So(n.definition);if(i!==null)for(let a=0,s=r.length;a<s;++a){let l=r[a].attributeName;l===null||i[l]===void 0||n.onAttributeChangedCallback(l,null,o.getAttribute(l))}}),o[Xr].observe(o,{attributes:!0,attributeFilter:Object.keys(e)}))}connectBehaviors(){if(this.behaviorsConnected===!1){let e=this.behaviors;if(e!==null){this.guardBehaviorConnection=!0;for(let o of e.keys())o.connectedCallback&&o.connectedCallback(this);this.guardBehaviorConnection=!1}this.behaviorsConnected=!0}}disconnectBehaviors(){if(this.behaviorsConnected===!0){let e=this.behaviors;if(e!==null)for(let o of e.keys())o.disconnectedCallback&&o.disconnectedCallback(this);this.behaviorsConnected=!1}}disconnect(){this.stage===ne.connected&&(this.stage=ne.disconnecting,S.notify(this,Ur),this.view!==null&&this.view.unbind(),this.disconnectBehaviors(),this.stage=ne.disconnected)}onAttributeChangedCallback(e,o,r){let n=this.definition.attributeLookup[e];n!==void 0&&n.onAttributeChangedCallback(this.source,r)}emit(e,o,r){return this.stage===ne.connected?this.source.dispatchEvent(new CustomEvent(e,Object.assign(Object.assign({detail:o},Kc),r))):!1}renderTemplate(e){var o;let r=this.source,n=(o=Bo(r))!==null&&o!==void 0?o:r;if(this.view!==null)this.view.dispose(),this.view=null;else if((!this.needsInitialization||this.hasExistingShadowRoot)&&(!this.hasExistingShadowRoot||!this.needsInitialization))for(let i=n.firstChild;i!==null;i=n.firstChild)n.removeChild(i);if(e){let i=this.hasExistingShadowRoot&&this.needsInitialization,a=!1;i&&t.hydrationHook&&(a=t.hydrationHook(this,e,r,n)),a||this.renderClientSide(e,r,n),this._resolvePrerendered(i),this._resolveHydrated(a)}else this.needsInitialization&&(this._resolvePrerendered(!1),this._resolveHydrated(!1))}renderClientSide(e,o,r){if(this.hasExistingShadowRoot){for(let n=r.firstChild;n!==null;n=r.firstChild)r.removeChild(n);this.hasExistingShadowRoot=!1}this.view=e.render(o,r,o),this.view.sourceLifetime=Je.coupled}static forCustomElement(e,o=!1){let r=e.$fastController;if(r!==void 0&&!o)return r;let n=ve.getForInstance(e);if(n===void 0)throw L.error(z.missingElementDefinition);if(n.template===void 0&&Gn(n,e)){let i=S.getNotifier(n),a={handleChange:()=>{i.unsubscribe(a,"template"),Un(n,s=>{let l=s;t.forCustomElement(l,!0),l.isConnected&&l.$fastController.connect()})}};i.subscribe(a,"template")}return e.$fastController=new Qn(e,n)}static setStrategy(e){Qn=e}static installHydrationHook(e){t.hydrationHook=e}};Qe.hydrationHook=null;oe(Qe);Qe.setStrategy(Qe);function wo(t){var e;return"adoptedStyleSheets"in t?t:(e=Bo(t))!==null&&e!==void 0?e:t.getRootNode()}var $o=class t{constructor(e){let o=t.styleSheetCache;this.sheets=e.map(r=>{if(r instanceof CSSStyleSheet)return r;let n=o.get(r);return n===void 0&&(n=new CSSStyleSheet,n.replaceSync(r),o.set(r,n)),n})}addStylesTo(e){ti(wo(e),this.sheets)}removeStylesFrom(e){oi(wo(e),this.sheets)}};$o.styleSheetCache=new Map;var Yc=0,Jc=()=>`fast-${++Yc}`;function Zn(t){return t===document?document.body:t}var qr=class{constructor(e){this.styles=e,this.styleClass=Jc()}addStylesTo(e){e=Zn(wo(e));let o=this.styles,r=this.styleClass;for(let n=0;n<o.length;n++){let i=document.createElement("style");i.innerHTML=o[n],i.className=r,e.append(i)}}removeStylesFrom(e){e=Zn(wo(e));let o=e.querySelectorAll(`.${this.styleClass}`);for(let r=0,n=o.length;r<n;++r)e.removeChild(o[r])}},ti=(t,e)=>{t.adoptedStyleSheets=[...t.adoptedStyleSheets,...e]},oi=(t,e)=>{t.adoptedStyleSheets=t.adoptedStyleSheets.filter(o=>e.indexOf(o)===-1)};if(re.supportsAdoptedStyleSheets){try{document.adoptedStyleSheets.push(),document.adoptedStyleSheets.splice(),ti=(t,e)=>{t.adoptedStyleSheets.push(...e)},oi=(t,e)=>{for(let o of e){let r=t.adoptedStyleSheets.indexOf(o);r!==-1&&t.adoptedStyleSheets.splice(r,1)}}}catch{}re.setDefaultStrategy($o)}else re.setDefaultStrategy(qr);function ri(t){let e=class extends t{constructor(){super(),Qe.forCustomElement(this)}$emit(o,r,n){return this.$fastController.emit(o,r,n)}connectedCallback(){this.$fastController.connect()}disconnectedCallback(){this.$fastController.disconnect()}attributeChangedCallback(o,r,n){this.$fastController.onAttributeChangedCallback(o,r,n)}};return ve.registerBaseType(e),e}function Qc(t){return typeof t?.then=="function"}function Zc(t,e,o){return Array.isArray(e)&&(o=e,e=void 0),($e(t)?ve.compose(t,e):ve.compose(this,t)).then(n=>{Wr(n,n.registry,o);let i=Gr(n);return Qc(i)?i.then(()=>n.define().type):n.define().type})}function ed(t){return ri(t)}var N=Object.assign(ri(HTMLElement),{from:ed,define:Zc});function fe(t,e,o){return Object.assign({},o,{get(){return S.trackVolatile(),o.get.apply(this)}})}var Kr=yt(),Yr=Object.freeze({getForInstance:Kr.getForInstance,getByType:Kr.getByType,define(t){return Kr.register({type:t}),t}});function ni(t,e){let o=[],r="";for(let n=0,i=t.length-1;n<i;++n){r+=t[n];let a=e[n];Yr.getForInstance(a)!==void 0&&(a=a.createCSS()),a instanceof re||a instanceof CSSStyleSheet?(r.trim()!==""&&(o.push(r),r=""),o.push(a)):r+=a}return r+=t[t.length-1],r.trim()!==""&&o.push(r),o}var v=((t,...e)=>new re(ni(t,e))),Po=class{constructor(e){this.value=e.length===0?"":e.length===1?e[0]:new re(e)}createCSS(){return this.value}};Yr.define(Po);v.partial=(t,...e)=>new Po(ni(t,e));var Jr=`fast-${Math.random().toString(36).substring(2,8)}`,Fo=`${Jr}{`,Gt=`}${Jr}`,td=Gt.length,od=0,Ut=()=>`${Jr}-${++od}`,No=Object.freeze({interpolation:t=>`${Fo}${t}${Gt}`,attribute:t=>`${Ut()}="${Fo}${t}${Gt}"`,comment:t=>`<!--${Fo}${t}${Gt}-->`}),Xt=Object.freeze({parse(t,e){let o=t.split(Fo);if(o.length===1)return null;let r=[];for(let n=0,i=o.length;n<i;++n){let a=o[n],s=a.indexOf(Gt),l;if(s===-1)l=a;else{let d=a.substring(0,s);r.push(e[d]),l=a.substring(s+td)}l!==""&&r.push(l)}return r}});var Qr=yt(),Q=Object.freeze({getForInstance:Qr.getForInstance,getByType:Qr.getByType,define(t,e){return e=e||{},e.type=t,Qr.register(e),t},assignAspect(t,e){if(!e){t.aspectType=C.content;return}switch(t.sourceAspect=e,e[0]){case":":t.targetAspect=e.substring(1),t.aspectType=t.targetAspect==="classList"?C.tokenList:C.property;break;case"?":t.targetAspect=e.substring(1),t.aspectType=C.booleanAttribute;break;case"@":t.targetAspect=e.substring(1),t.aspectType=C.event;break;default:t.targetAspect=e,t.aspectType=C.attribute;break}}});var st=class{constructor(e){this.options=e}createHTML(e){return No.attribute(e(this))}createBehavior(){return this}};oe(st);var rd=t=>t.nodeType===1,Zr=t=>t?e=>e.nodeType===1&&e.matches(t):rd,qt=class extends st{get id(){return this._id}set id(e){this._id=e,this._controllerProperty=`${e}-c`}bind(e){let o=e.targets[this.targetNodeId];o[this._controllerProperty]=e,this.updateTarget(e.source,this.computeNodes(o)),this.observe(o),e.onUnbind(this)}unbind(e){let o=e.targets[this.targetNodeId];this.updateTarget(e.source,Tn),this.disconnect(o),o[this._controllerProperty]=null}getSource(e){return e[this._controllerProperty].source}updateTarget(e,o){e[this.options.property]=o}computeNodes(e){let o=this.getNodes(e);return"filter"in this.options&&(o=o.filter(this.options.filter)),o}};var nd=Symbol(),si=new WeakMap;function id(t){let e=Object.freeze(Object.assign(Object.assign({},t),{[nd]:!0}));return si.set(e,e),e}function ii(t){return t.nodeType===Node.COMMENT_NODE}function ai(t){let e=t.getAttribute("data-fe");if(e===null)return null;let o=e.trim();if(!/^\d+$/.test(o))throw L.error(z.invalidHydrationAttributeMarker,{value:e});let r=parseInt(o,10);if(r<1)throw L.error(z.invalidHydrationAttributeMarker,{value:e});return r}var Pt=id({attributeMarkerName:"data-fe",contentBindingStartMarker(){return"fe:b"},contentBindingEndMarker(){return"fe:/b"},repeatStartMarker(){return"fe:r"},repeatEndMarker(){return"fe:/r"},elementBoundaryStartMarker(){return"fe:e"},elementBoundaryEndMarker(){return"fe:/e"},parseAttributeBindingCount:ai,resolveAttributeBindings(t,e,o){let r=ai(t);return r!==null?{factoryIndices:Array.from({length:r},(i,a)=>e+a),nextFactoryPointer:e+r,cleanup:()=>t.removeAttribute("data-fe")}:null},resolveContentBinding(t,e,o){return t==="fe:b"?{factoryIndices:[e],nextFactoryPointer:e+1}:null},isContentBindingStartMarker(t){return t==="fe:b"},isContentBindingEndMarker(t){return t==="fe:/b"},isRepeatViewStartMarker(t){return t==="fe:r"},isRepeatViewEndMarker(t){return t==="fe:/r"},isElementBoundaryStartMarker(t){return ii(t)&&t.data==="fe:e"},isElementBoundaryEndMarker(t){return ii(t)&&t.data==="fe:/e"}}),ad=si.get(Pt);function li(){return ad}var Kt=Symbol.for("fe-hydration");function Ao(t){return t[Kt]===Kt}var ci="unknown",di="content following `<!--fe:b-->` content binding marker",ui="matching `<!--fe:/b-->` content binding close marker",pi="matching `<!--fe:/e-->` element boundary close marker";function hi(t,e){let o=e?`: ${e}`:"";return`Hydration mismatch in <${t}>${o}. Install hydrationDebugger() from "@microsoft/fast-element/hydration.js" and pass it as enableHydration({ debugger: hydrationDebugger() }) for an "Expected / Received" report including the SSR HTML snippet.`}function en(t){return`no more attribute bindings (template defines ${t})`}function fi(t){return`no more content bindings (template defines ${t})`}function gi(t,e){let o=(t??ci).toLowerCase();return hi(o,e)}var sd={formatBindingMismatch(t,e,o,r){return{message:gi(r,void 0)}},formatStructuralError(t,e,o){return{message:gi(e,o)}}},ld=sd;function Co(){return ld}function To(t){var e;return t?(e=t.getRootNode().host)===null||e===void 0?void 0:e.nodeName:void 0}var tn,on,Kp=(tn=Object.getOwnPropertyDescriptor(Object.getPrototypeOf(customElements),"define"))===null||tn===void 0?void 0:tn.value,Yp=(on=Object.getOwnPropertyDescriptor(Array.prototype,Symbol.iterator))===null||on===void 0?void 0:on.value,cd=new WeakMap;function mi(t){return cd.get(Object.getPrototypeOf(t))===!0}function Io(t){return t.nodeType===8}function dd(t){return t.nodeType===3}function vi(t){return Io(t)||dd(t)?t.data.length:t.childNodes.length}var xi=133;function rn(t,e){let o=document.createRange();return o.setStart(t,0),o.setEnd(e,vi(e)),o}function bi(t,e,o=t){let r=rn(t,e),n=r.startContainer===t?document.createTreeWalker(r.commonAncestorContainer,xi):null,i=e.contains(o),a=!1;n!==null&&(n.currentNode=o);function s(l){if(n===null||!a&&l&&n.currentNode.contains(e))return null;let d=n.currentNode,c=l?n.nextSibling():n.nextNode();return a||!i||e.contains(c)?(c===e&&(i=!0),c):(n.currentNode=d,null)}return[s,()=>{if(n!==null&&!a&&(r.startContainer!==t||r.endContainer!==e||r.endOffset!==vi(e)||n.currentNode!==t&&n.currentNode!==e&&!r.intersectsNode(n.currentNode))){let l=n.currentNode;n=document.createTreeWalker(n.root,n.whatToShow,{acceptNode:d=>r.comparePoint(d,0)===0?NodeFilter.FILTER_ACCEPT:NodeFilter.FILTER_REJECT}),n.currentNode=l,a=!0}}]}function yi(t,e){let o=t.parentNode;if(o===null||o!==e.parentNode||t!==e&&!(t.compareDocumentPosition(e)&Node.DOCUMENT_POSITION_FOLLOWING)){let[a,s]=bi(t,e);return[a,s,()=>{}]}let r=t,n=null;function i(a=!1){if(n!==null)return n[0](a);if(a&&r===e)return null;let s=r;do if(a){if(s===e)return null;s=s.nextSibling}else{let l=s;for(s=s.firstChild;s===null;){if(l===e)return null;if(s=l.nextSibling,l=l.parentNode,l===o||l===null)break}}while(s!==null&&!(xi&1<<s.nodeType-1));return s!==null&&(r=s),s}return[i,()=>n?.[1](),()=>{n??(n=bi(t,e,r))}]}var Yt=class extends Error{constructor(e,o,r,n,i){super(e),this.factories=o,this.node=r,this.expected=n,this.received=i}},ki=Element.prototype.removeAttribute,Si=Element.prototype.getAttribute,ud=Element.prototype.hasAttribute;function wi(t,e,o){let r=t;for(;r!==null;){let n=Object.getOwnPropertyDescriptor(r,e);if(n!==void 0)return n.value===o;r=Object.getPrototypeOf(r)}return!1}function Bi(t,e){return e?ud.call(t,"is")||!wi(t,"removeAttribute",ki):t.localName.includes("-")||t.hasAttribute("is")||"attributeChangedCallback"in t||t.removeAttribute!==ki}function Ft(t,e,o){let r=Co().formatStructuralError(t,To(t),o);throw new Yt(r.message,e,t,r.expected,r.received)}function $i(t,e,o){var r;let[n,i,a]=yi(t,e),s={},l={},d=li(),c=d===Pt;d!==Pt&&a();let f=fd(o),x=f,h=t;for(;h!==null;){switch(h.nodeType){case Node.ELEMENT_NODE:{let m=h,y=c&&m.localName.includes("-"),F=y&&mi(m);if((y?!wi(m,"getAttribute",Si):m.getAttribute!==Si)&&a(),c){let T=Pt.parseAttributeBindingCount(m);if(T!==null){T>4294967295&&Pt.resolveAttributeBindings(m,x,f);for(let M=0;M<T;M++){let we=o[x++];we||Ft(h,o,en(o.length)),Jt(we,h,s)}Bi(m,F)&&a(),m.removeAttribute("data-fe"),i()}break}let k=d.resolveAttributeBindings(m,x,f);if(k!==null){x=k.nextFactoryPointer;for(let T of k.factoryIndices){let M=o[T];M||Ft(h,o,en(o.length)),Jt(M,h,s)}Bi(m,!1)&&a(),(r=k.cleanup)===null||r===void 0||r.call(k),i()}break}case 8:{let m=h.data;if(c?m==="fe:e":d.isElementBoundaryStartMarker(h))h.data="",hd(n,o,h,d,c);else{let y;if(c){if(m!=="fe:b")break;y=x++}else{let k=d.resolveContentBinding(m,x,f);if(k===null)break;x=k.nextFactoryPointer,y=k.factoryIndices[0]}let F=o[y];F||Ft(h,o,fi(o.length)),pd(h,n,F,o,s,l,d,c)}break}}h=n()}return{targets:s,boundaries:l}}function pd(t,e,o,r,n,i,a,s){let l=e(!0);t.data="",l===null&&Ft(t,r,di);let d=l,c=0;for(;l!==null;){if(Io(l)){if(s?l.data==="fe:b":a.isContentBindingStartMarker(l.data))c++;else if(s?l.data==="fe:/b":a.isContentBindingEndMarker(l.data)){if(c===0)break;c--}}l=e(!0)}l===null&&Ft(t,r,ui),l.data="",l!==d&&l.previousSibling!==null&&(i[o.targetNodeId]={first:d,last:l.previousSibling}),Jt(o,l,n)}function hd(t,e,o,r,n){let i=0,a=t(!0);for(;a!==null;){if(Io(a)){if(n?a.data==="fe:e":r.isElementBoundaryStartMarker(a))a.data="",i++;else if((n?a.data==="fe:/e":r.isElementBoundaryEndMarker(a))&&(a.data="",i--===0))return}a=t(!0)}Ft(o,e,pi)}function fd(t){let e=0;for(;e<t.length&&t[e].targetNodeId==="h";)e++;return e}function Jt(t,e,o){let r=t.targetNodeId;if(r===void 0)throw new Error("Factory could not be target to the node");o[r]=e}function Nt(t,e){let o=t.parentNode,r=t,n;for(;r!==e;){if(n=r.nextSibling,!n)throw new Error(`Unmatched first/last child inside "${e.getRootNode().host.nodeName}".`);o.removeChild(r),r=n}o.removeChild(e)}var Qt=class{constructor(){this.index=0,this.length=0}get event(){return ze.getEvent()}get isEven(){return this.index%2===0}get isOdd(){return this.index%2!==0}get isFirst(){return this.index===0}get isInMiddle(){return!this.isFirst&&!this.isLast}get isLast(){return this.index===this.length-1}eventDetail(){return this.event.detail}eventTarget(){return this.event.target}},lt=class extends Qt{constructor(e,o,r){super(),this.fragment=e,this.factories=o,this.targets=r,this.behaviors=null,this.unbindables=[],this.source=null,this.isBound=!1,this.sourceLifetime=Je.unknown,this._skipAttrUpdates=!1,this.isPrerendered=Promise.resolve(!1),this.isHydrated=Promise.resolve(!1),this.context=this,this.firstChild=e.firstChild,this.lastChild=e.lastChild}appendTo(e){e.appendChild(this.fragment)}insertBefore(e){if(this.fragment.hasChildNodes())e.parentNode.insertBefore(this.fragment,e);else{let o=this.lastChild;if(e.previousSibling===o)return;let r=e.parentNode,n=this.firstChild,i;for(;n!==o;)i=n.nextSibling,r.insertBefore(n,e),n=i;r.insertBefore(o,e)}}remove(){let e=this.fragment,o=this.lastChild,r=this.firstChild,n;for(;r!==o;)n=r.nextSibling,e.appendChild(r),r=n;e.appendChild(o)}dispose(){Nt(this.firstChild,this.lastChild),this.unbind()}onUnbind(e){this.unbindables.push(e)}bind(e,o=this){if(this.source===e&&this.context===o)return;let r=this.behaviors;if(r===null){this.source=e,this.context=o,this.behaviors=r=new Array(this.factories.length);let n=this.factories;for(let i=0,a=n.length;i<a;++i){let s=n[i].createBehavior();s.bind(this),r[i]=s}}else{this.source!==null&&this.evaluateUnbindables(),this.isBound=!1,this.source=e,this.context=o;for(let n=0,i=r.length;n<i;++n)r[n].bind(this)}this.isBound=!0}unbind(){!this.isBound||this.source===null||(this.evaluateUnbindables(),this.source=null,this.context=this,this.isBound=!1)}evaluateUnbindables(){let e=this.unbindables;for(let o=0,r=e.length;o<r;++o)e[o].unbind(this);e.length=0}static disposeContiguousBatch(e){if(e.length!==0){Nt(e[0].firstChild,e[e.length-1].lastChild);for(let o=0,r=e.length;o<r;++o)e[o].unbind()}}};oe(lt);S.defineProperty(lt.prototype,"index");S.defineProperty(lt.prototype,"length");var Pi,ct={unhydrated:"unhydrated",hydrating:"hydrating",hydrated:"hydrated"},nn=class extends Error{constructor(e,o,r,n,i,a){super(e),this.factory=o,this.fragment=r,this.templateString=n,this.expected=i,this.received=a}},an=class extends Qt{get hydrationStage(){return this._hydrationStage}get targets(){return this._targets}get bindingViewBoundaries(){return this._bindingViewBoundaries}constructor(e,o,r,n){super(),this.firstChild=e,this.lastChild=o,this.sourceTemplate=r,this.hostBindingTarget=n,this[Pi]=Kt,this.context=this,this.source=null,this.isBound=!1,this.sourceLifetime=Je.unknown,this.unbindables=[],this.fragment=null,this.behaviors=null,this._hydrationStage=ct.unhydrated,this._bindingViewBoundaries={},this._targets={},this.factories=r.compile().factories}insertBefore(e){if(this.fragment!==null)if(this.fragment.hasChildNodes())e.parentNode.insertBefore(this.fragment,e);else{let o=this.lastChild;if(e.previousSibling===o)return;let r=e.parentNode,n=this.firstChild,i;for(;n!==o;)i=n.nextSibling,r.insertBefore(n,e),n=i;r.insertBefore(o,e)}}appendTo(e){this.fragment!==null&&e.appendChild(this.fragment)}remove(){let e=this.fragment||(this.fragment=document.createDocumentFragment()),o=this.lastChild,r=this.firstChild,n;for(;r!==o;){if(n=r.nextSibling,!n)throw new Error(`Unmatched first/last child inside "${o.getRootNode().host.nodeName}".`);e.appendChild(r),r=n}e.appendChild(o)}bind(e,o=this){if(this.source===e&&this.context===o)return;this.hydrationStage!==ct.hydrated&&(this._hydrationStage=ct.hydrating);let r=this.behaviors;if(r===null){this.source=e,this.context=o;try{let{targets:i,boundaries:a}=$i(this.firstChild,this.lastChild,this.factories);this._targets=i,this._bindingViewBoundaries=a}catch(i){if(i instanceof Yt){let a=this.sourceTemplate.html;typeof a!="string"&&(a=a.innerHTML),i.templateString=a}throw i}this.behaviors=r=new Array(this.factories.length);let n=this.factories;for(let i=0,a=n.length;i<a;++i){let s=n[i];if(s.targetNodeId==="h"&&this.hostBindingTarget&&Jt(s,this.hostBindingTarget,this._targets),s.targetNodeId in this.targets){let l=s.createBehavior();l.bind(this),r[i]=l}else{let l=this.sourceTemplate.html;typeof l!="string"&&(l=l.innerHTML);let d=rn(this.firstChild,this.lastChild).cloneContents(),c=Co().formatBindingMismatch(s,this.firstChild,this.lastChild,To(this.firstChild));throw new nn(c.message,s,d,l,c.expected,c.received)}}}else{this.source!==null&&this.evaluateUnbindables(),this.isBound=!1,this.source=e,this.context=o;for(let n=0,i=r.length;n<i;++n)r[n].bind(this)}this.isBound=!0,this._hydrationStage=ct.hydrated}unbind(){!this.isBound||this.source===null||(this.evaluateUnbindables(),this.source=null,this.context=this,this.isBound=!1)}dispose(){Nt(this.firstChild,this.lastChild),this.unbind()}onUnbind(e){this.unbindables.push(e)}evaluateUnbindables(){let e=this.unbindables;for(let o=0,r=e.length;o<r;++o)e[o].unbind(this);e.length=0}};Pi=Kt;oe(an);function gd(t){return t.create!==void 0}function Fi(t,e){if(t.nodeType!==8){t.textContent=e;return}let o=t.$fastText;o!==void 0&&(o.textContent=e),e===""?o?.remove():(o===void 0&&(t.$fastText=o=document.createTextNode(e)),o.parentNode!==t.parentNode&&t.parentNode.insertBefore(o,t))}function md(t,e,o,r){if(o==null&&(o=""),gd(o)){Fi(t,"");let n=t.$fastView;if(n===void 0)if(Ao(r)&&Ao(o)&&r.bindingViewBoundaries[this.targetNodeId]!==void 0&&r.hydrationStage!==ct.hydrated){let i=r.bindingViewBoundaries[this.targetNodeId];n=o.hydrate(i.first,i.last)}else n=o.create();else t.$fastTemplate!==o&&(n.isComposed&&(n.remove(),n.unbind()),n=o.create());n.isComposed?n.needsBindOnly&&(n.needsBindOnly=!1,n.bind(r.source,r.context)):(n.isComposed=!0,n.bind(r.source,r.context),n.insertBefore(t),t.$fastView=n,t.$fastTemplate=o)}else{let n=t.$fastView;if(n!==void 0&&n.isComposed&&(n.isComposed=!1,n.remove(),n.needsBindOnly?n.needsBindOnly=!1:n.unbind()),n===void 0&&Ao(r)&&r.hydrationStage!==ct.hydrated){let i=r.bindingViewBoundaries[this.targetNodeId];i!==void 0&&(t.nodeType===8&&i.first===i.last&&i.first.nodeType===3?t.$fastText=i.first:Nt(i.first,i.last),delete r.bindingViewBoundaries[this.targetNodeId])}Fi(t,o)}}function bd(t,e,o){var r;let n=`${this.id}-t`,i=(r=t[n])!==null&&r!==void 0?r:t[n]={v:0,cv:Object.create(null)},a=i.cv,s=i.v,l=t[e];if(o!=null&&o.length){let d=o.split(/\s+/);for(let c=0,f=d.length;c<f;++c){let x=d[c];x!==""&&(a[x]=s,l.add(x))}}if(i.v=s+1,s!==0){s-=1;for(let d in a)a[d]===s&&l.remove(d)}}var vd={[C.attribute]:De.setAttribute,[C.booleanAttribute]:De.setBooleanAttribute,[C.property]:(t,e,o)=>t[e]=o,[C.content]:md,[C.tokenList]:bd,[C.event]:()=>{}},xe=class{constructor(e){this.updateTarget=null,this.aspectType=C.content,this.dataBinding=e}createHTML(e){return No.interpolation(e(this))}createBehavior(){var e;if(this.updateTarget===null){let o=vd[this.aspectType],r=(e=this.dataBinding.policy)!==null&&e!==void 0?e:this.policy;if(!o)throw L.error(z.unsupportedBindingBehavior);this.data=`${this.id}-d`,this.updateTarget=r.protect(this.targetTagName,this.aspectType,this.targetAspect,o)}return this}bind(e){var o;let r=e.targets[this.targetNodeId];switch(this.aspectType){case C.event:r[this.data]=e,r.addEventListener(this.targetAspect,this,this.dataBinding.options);break;case C.content:e.onUnbind(this);default:{let n=(o=r[this.data])!==null&&o!==void 0?o:r[this.data]=this.dataBinding.createObserver(this,this);n.target=r,n.controller=e;let i=n.bind(e);if(e._skipAttrUpdates&&(this.aspectType===C.attribute||this.aspectType===C.booleanAttribute))break;this.updateTarget(r,this.targetAspect,i,e);break}}}unbind(e){let r=e.targets[this.targetNodeId].$fastView;r!==void 0&&r.isComposed&&(r.unbind(),r.needsBindOnly=!0)}handleEvent(e){let o=e.currentTarget[this.data];if(o.isBound){ze.setEvent(e);let r=this.dataBinding.evaluate(o.source,o.context);ze.setEvent(null),r!==!0&&e.preventDefault()}}handleChange(e,o){let r=o.controller;if(!r.isBound)return;let n=o.target;this.updateTarget(n,this.targetAspect,o.bind(r),r)}};Q.define(xe,{aspected:!0});var Ti=(t,e)=>`${t}.${e}`,Ni={},Fe={index:0,node:null};function Ai(t){t.startsWith("fast-")||L.warn(z.hostBindingWithoutHost,{name:t})}var xd=new Proxy(document.createElement("div"),{get(t,e){Ai(e);let o=Reflect.get(t,e);return $e(o)?o.bind(t):o},set(t,e,o){return Ai(e),Reflect.set(t,e,o)}}),sn=class{constructor(e,o,r){this.fragment=e,this.directives=o,this.policy=r,this.proto=null,this.nodeIds=new Set,this.descriptors={},this.factories=[]}addFactory(e,o,r,n,i){var a,s;this.nodeIds.has(r)||(this.nodeIds.add(r),this.addTargetDescriptor(o,r,n)),e.id=(a=e.id)!==null&&a!==void 0?a:Ut(),e.targetNodeId=r,e.targetTagName=i,e.policy=(s=e.policy)!==null&&s!==void 0?s:this.policy,this.factories.push(e)}freeze(){return this.proto=Object.create(null,this.descriptors),this}addTargetDescriptor(e,o,r){let n=this.descriptors;if(o==="r"||o==="h"||n[o])return;if(!n[e]){let a=e.lastIndexOf("."),s=e.substring(0,a),l=parseInt(e.substring(a+1),10);this.addTargetDescriptor(s,e,l)}let i=Ni[o];if(!i){let a=`_${o}`;Ni[o]=i={get(){var s;return(s=this[a])!==null&&s!==void 0?s:this[a]=this[e].childNodes[r]}}}n[o]=i}createView(e){let o=this.fragment.cloneNode(!0),r=Object.create(this.proto);r.r=o,r.h=e??xd;for(let n of this.nodeIds)Reflect.get(r,n);return new lt(o,this.factories,r)}};function Ii(t,e,o,r,n,i=!1){let a=o.attributes,s=t.directives;for(let l=0,d=a.length;l<d;++l){let c=a[l],f=c.value,x=Xt.parse(f,s),h=null;x===null?i&&(h=new xe(bo(()=>f,t.policy)),Q.assignAspect(h,c.name)):h=Oo.aggregate(x,t.policy),h!==null&&(o.removeAttributeNode(c),l--,d--,t.addFactory(h,e,r,n,o.tagName))}}function yd(t,e,o,r,n){let i=Xt.parse(e.textContent,t.directives);if(i===null)return Fe.node=e.nextSibling,Fe.index=n+1,Fe;let a,s=a=e;for(let l=0,d=i.length;l<d;++l){let c=i[l];if(l!==0&&(n++,r=Ti(o,n),a=s.parentNode.insertBefore(document.createTextNode(""),s.nextSibling)),J(c))a.textContent=c;else{if(Q.assignAspect(c),c instanceof xe){let f=document.createComment("");a.parentNode.replaceChild(f,a),a=f}else a.textContent=" ";t.addFactory(c,o,r,n,null)}s=a}return Fe.index=n+1,Fe.node=s.nextSibling,Fe}function Oi(t,e,o){let r=0,n=e.firstChild;for(;n;){let i=kd(t,o,n,r);n=i.node,r=i.index}}function kd(t,e,o,r){let n=Ti(e,r);switch(o.nodeType){case 1:Ii(t,e,o,n,r),Oi(t,o,n);break;case 3:return yd(t,o,e,n,r);case 8:{let i=Xt.parse(o.data,t.directives);i!==null&&t.addFactory(Oo.aggregate(i),e,n,r,null);break}}return Fe.index=r+1,Fe.node=o.nextSibling,Fe}function Sd(t,e){if(!t||t.nodeType!==8&&t.nodeType!==3)return!1;let o=Xt.parse(t.data,e);return o!==null&&(t.nodeType===8||!J(o[0]))}var Ci="TEMPLATE",Oo={compile(t,e,o=De.policy){let r;if(J(t)){r=document.createElement(Ci),r.innerHTML=o.createHTML(t);let a=r.content.firstElementChild;a!==null&&a.tagName===Ci&&(r=a)}else r=t;!r.content.firstChild&&!r.content.lastChild&&r.content.appendChild(document.createComment(""));let n=document.adoptNode(r.content),i=new sn(n,e,o);return Ii(i,"",r,"h",0,!0),(Sd(n.firstChild,e)||n.childNodes.length===1&&Object.keys(e).length>0)&&n.insertBefore(document.createComment(""),n.firstChild),Oi(i,n,"r"),Fe.node=null,i.freeze()},setDefaultStrategy(t){this.compile=t},aggregate(t,e=De.policy){if(t.length===1)return t[0];let o,r=!1,n,i=t.length,a=t.map(d=>J(d)?()=>d:(o=d.sourceAspect||o,r=r||d.dataBinding.isVolatile,n=n||d.dataBinding.policy,d.dataBinding.evaluate)),s=(d,c)=>{let f="";for(let x=0;x<i;++x)f+=a[x](d,c);return f},l=new xe(vo(s,n??e,r));return Q.assignAspect(l,o),l}};var Zt=class extends st{bind(e){e.source[this.options]=e.targets[this.targetNodeId]}};Q.define(Zt);var W=t=>new Zt(t);var Bd=/([ \x09\x0a\x0c\x0d])([^\0-\x1F\x7F-\x9F "'>=/]+)([ \x09\x0a\x0c\x0d]*=[ \x09\x0a\x0c\x0d]*(?:[^ \x09\x0a\x0c\x0d"'`<>=]*|"[^"]*|'[^']*))$/,wd=Object.create(null),ye=class{constructor(e,o=wd){this.html=e,this.factories=o}createHTML(e){let o=this.factories;for(let r in o)e(o[r]);return this.html}};ye.empty=new ye("");Q.define(ye);function $d(t,e,o,r=Q.getForInstance(t)){if(r.aspected){let n=Bd.exec(e);n!==null&&Q.assignAspect(t,n[2])}return t.createHTML(o)}var eo=class t{constructor(e,o={},r){this.policy=r,this.result=null,this.html=e,this.factories=o}compile(){return this.result===null&&(this.result=Oo.compile(this.html,this.factories,this.policy)),this.result}inline(){return new ye(J(this.html)?this.html:this.html.innerHTML,this.factories)}withPolicy(e){if(this.result)throw L.error(z.cannotSetTemplatePolicyAfterCompilation);if(this.policy)throw L.error(z.onlySetTemplatePolicyOnce);return this.policy=e,this}render(e,o,r){let n=this.create(r);return n.bind(e),n.appendTo(o),n}create(e){return this.compile().createView(e)}static create(e,o,r){let n="",i=Object.create(null),a=s=>{var l;let d=(l=s.id)!==null&&l!==void 0?l:s.id=Ut();return i[d]=s,d};for(let s=0,l=e.length-1;s<l;++s){let d=e[s],c=o[s],f;if(n+=d,$e(c))c=new xe(vo(c));else if(c instanceof Ye)c=new xe(c);else if(!(f=Q.getForInstance(c))){let x=c;c=new xe(bo(()=>x))}n+=$d(c,d,a,f)}return new t(n+e[e.length-1],i,r)}};oe(eo);var w=((t,...e)=>{if(Array.isArray(t)&&Array.isArray(t.raw))return eo.create(t,e);throw L.error(z.directCallToHTMLTagNotAllowed)});w.partial=t=>new ye(t);var zi="slotchange",to=class extends qt{observe(e){e.addEventListener(zi,this)}disconnect(e){e.removeEventListener(zi,this)}getNodes(e){return e.assignedNodes(this.options)}handleEvent(e){let o=e.currentTarget;this.updateTarget(this.getSource(o),this.computeNodes(o))}};Q.define(to);function Ne(t){return J(t)&&(t={property:t}),new to(t)}var Pd=":host([hidden]){display:none}";function I(t){return`${Pd}:host{display:${t}}`}var X="var(--colorNeutralForeground1)",zo="var(--colorNeutralForeground1Hover)",Ei="var(--colorNeutralForeground1Pressed)";var ke="var(--colorNeutralForeground2)",Eo="var(--colorNeutralForeground2Hover)",Do="var(--colorNeutralForeground2Pressed)";var ln="var(--colorNeutralForeground2BrandHover)",cn="var(--colorNeutralForeground2BrandPressed)";var _="var(--colorNeutralForeground3)";var Di="var(--colorNeutralForeground4)";var G="var(--colorNeutralForegroundDisabled)";var Ri="var(--colorCompoundBrandForeground1Hover)";var Re="var(--colorNeutralForegroundOnBrand)",Ro="var(--colorNeutralForegroundInverted)";var Ho="var(--colorNeutralForegroundStaticInverted)";var oo="var(--colorBrandForeground1)",Hi="var(--colorBrandForeground2)";var Mi="var(--colorNeutralForeground1Static)";var R="var(--colorNeutralBackground1)",Mo="var(--colorNeutralBackground1Hover)",Lo="var(--colorNeutralBackground1Pressed)";var _o="var(--colorNeutralBackground3)";var Li="var(--colorNeutralBackground4)";var _i="var(--colorNeutralBackground5)";var ji="var(--colorNeutralBackground6)";var Vi="var(--colorSubtleBackground)",jo="var(--colorSubtleBackgroundHover)",ro="var(--colorSubtleBackgroundPressed)";var Ze="var(--colorTransparentBackground)",dn="var(--colorTransparentBackgroundHover)",un="var(--colorTransparentBackgroundPressed)";var At="var(--colorNeutralBackgroundDisabled)";var pn="var(--colorBackgroundOverlay)";var Vo="var(--colorBrandBackground)",Wi="var(--colorBrandBackgroundHover)",Gi="var(--colorBrandBackgroundPressed)";var Ui="var(--colorCompoundBrandBackground)",Xi="var(--colorCompoundBrandBackgroundHover)",qi="var(--colorCompoundBrandBackgroundPressed)",hn="var(--colorBrandBackgroundStatic)",Ki="var(--colorBrandBackground2)";var Ct="var(--colorNeutralStrokeAccessible)",Yi="var(--colorNeutralStrokeAccessibleHover)",Ji="var(--colorNeutralStrokeAccessiblePressed)";var et="var(--colorNeutralStroke1)",dt="var(--colorNeutralStroke1Hover)",Wo="var(--colorNeutralStroke1Pressed)";var Tt="var(--colorNeutralStroke2)",Qi="var(--colorNeutralStroke3)";var Zi="var(--colorNeutralStrokeOnBrand2)";var Go="var(--colorBrandStroke1)",Uo="var(--colorBrandStroke2)";var Ae="var(--colorCompoundBrandStroke)";var It="var(--colorNeutralStrokeDisabled)";var q="var(--colorTransparentStroke)",fn="var(--colorTransparentStrokeInteractive)";var Xo="var(--colorStrokeFocus1)",He="var(--colorStrokeFocus2)";var qo="var(--colorPaletteRedBackground1)",ea="var(--colorPaletteRedBackground2)",ta="var(--colorPaletteRedBackground3)";var Ko="var(--colorPaletteRedBorder1)";var oa="var(--colorPaletteRedForeground1)",ra="var(--colorPaletteRedForeground2)",gn="var(--colorPaletteRedForeground3)";var Yo="var(--colorPaletteGreenBackground1)";var na="var(--colorPaletteGreenBackground3)";var ia="var(--colorPaletteGreenBorder1)",aa="var(--colorPaletteGreenBorder2)",sa="var(--colorPaletteGreenForeground1)",la="var(--colorPaletteGreenForeground2)",ca="var(--colorPaletteGreenForeground3)";var Jo="var(--colorPaletteDarkOrangeBackground1)";var da="var(--colorPaletteDarkOrangeBackground3)";var Qo="var(--colorPaletteDarkOrangeBorder1)";var ua="var(--colorPaletteDarkOrangeForeground1)";var mn="var(--colorPaletteDarkOrangeForeground3)",pa="var(--colorPaletteYellowBackground1)";var ha="var(--colorPaletteYellowBackground3)";var fa="var(--colorPaletteYellowBorder1)";var Zo="var(--colorPaletteYellowForeground2)";var ga="var(--colorPaletteMarigoldBackground2)";var ma="var(--colorPaletteMarigoldForeground2)";var ba="var(--colorPaletteAnchorBackground2)";var va="var(--colorPaletteAnchorForeground2)",xa="var(--colorPaletteBeigeBackground2)";var ya="var(--colorPaletteBeigeForeground2)",ka="var(--colorPaletteBlueBackground2)";var Sa="var(--colorPaletteBlueForeground2)",Ba="var(--colorPaletteBrassBackground2)";var wa="var(--colorPaletteBrassForeground2)",$a="var(--colorPaletteBrownBackground2)";var Pa="var(--colorPaletteBrownForeground2)",Fa="var(--colorPaletteCornflowerBackground2)";var Na="var(--colorPaletteCornflowerForeground2)",Aa="var(--colorPaletteCranberryBackground2)";var Ca="var(--colorPaletteCranberryForeground2)",Ta="var(--colorPaletteDarkGreenBackground2)";var Ia="var(--colorPaletteDarkGreenForeground2)",Oa="var(--colorPaletteDarkRedBackground2)";var za="var(--colorPaletteDarkRedForeground2)",Ea="var(--colorPaletteForestBackground2)";var Da="var(--colorPaletteForestForeground2)",Ra="var(--colorPaletteGoldBackground2)";var Ha="var(--colorPaletteGoldForeground2)",Ma="var(--colorPaletteGrapeBackground2)";var La="var(--colorPaletteGrapeForeground2)",_a="var(--colorPaletteLavenderBackground2)";var ja="var(--colorPaletteLavenderForeground2)",Va="var(--colorPaletteLightTealBackground2)";var Wa="var(--colorPaletteLightTealForeground2)",Ga="var(--colorPaletteLilacBackground2)";var Ua="var(--colorPaletteLilacForeground2)",Xa="var(--colorPaletteMagentaBackground2)";var qa="var(--colorPaletteMagentaForeground2)",Ka="var(--colorPaletteMinkBackground2)";var Ya="var(--colorPaletteMinkForeground2)",Ja="var(--colorPaletteNavyBackground2)";var Qa="var(--colorPaletteNavyForeground2)",Za="var(--colorPalettePeachBackground2)";var es="var(--colorPalettePeachForeground2)",ts="var(--colorPalettePinkBackground2)";var os="var(--colorPalettePinkForeground2)",rs="var(--colorPalettePlatinumBackground2)";var ns="var(--colorPalettePlatinumForeground2)",is="var(--colorPalettePlumBackground2)";var as="var(--colorPalettePlumForeground2)",ss="var(--colorPalettePumpkinBackground2)";var ls="var(--colorPalettePumpkinForeground2)",cs="var(--colorPalettePurpleBackground2)";var ds="var(--colorPalettePurpleForeground2)",us="var(--colorPaletteRoyalBlueBackground2)";var ps="var(--colorPaletteRoyalBlueForeground2)",hs="var(--colorPaletteSeafoamBackground2)";var fs="var(--colorPaletteSeafoamForeground2)",gs="var(--colorPaletteSteelBackground2)";var ms="var(--colorPaletteSteelForeground2)",bs="var(--colorPaletteTealBackground2)";var vs="var(--colorPaletteTealForeground2)";var Ot="var(--borderRadiusNone)",ge="var(--borderRadiusSmall)",j="var(--borderRadiusMedium)",er="var(--borderRadiusLarge)",xs="var(--borderRadiusXLarge)";var ce="var(--borderRadiusCircular)",$="var(--fontFamilyBase)";var ut="var(--fontSizeBase100)",K="var(--fontSizeBase200)",ie="var(--fontSizeBase300)",Ce="var(--fontSizeBase400)",tr="var(--fontSizeBase500)",or="var(--fontSizeBase600)",ys="var(--fontSizeHero700)",ks="var(--fontSizeHero800)",Ss="var(--fontSizeHero900)",Bs="var(--fontSizeHero1000)",de="var(--fontWeightRegular)";var H="var(--fontWeightSemibold)",rr="var(--fontWeightBold)",no="var(--lineHeightBase100)",ae="var(--lineHeightBase200)",Z="var(--lineHeightBase300)",Te="var(--lineHeightBase400)",ws="var(--lineHeightBase500)",$s="var(--lineHeightBase600)",Ps="var(--lineHeightHero700)",Fs="var(--lineHeightHero800)",Ns="var(--lineHeightHero900)",As="var(--lineHeightHero1000)",Cs="var(--shadow2)",nr="var(--shadow4)",Ts="var(--shadow8)",ir="var(--shadow16)",Is="var(--shadow28)",Os="var(--shadow64)";var O="var(--strokeWidthThin)",ee="var(--strokeWidthThick)",te="var(--strokeWidthThicker)",io="var(--strokeWidthThickest)";var Se="var(--spacingHorizontalXXS)",Me="var(--spacingHorizontalXS)",me="var(--spacingHorizontalSNudge)",tt="var(--spacingHorizontalS)",Le="var(--spacingHorizontalMNudge)",ue="var(--spacingHorizontalM)",zs="var(--spacingHorizontalL)",Es="var(--spacingHorizontalXL)",Ds="var(--spacingHorizontalXXL)";var Rs="var(--spacingVerticalXXS)",bn="var(--spacingVerticalXS)",zt="var(--spacingVerticalSNudge)",pt="var(--spacingVerticalS)",Et="var(--spacingVerticalMNudge)";var Hs="var(--spacingVerticalL)";var Ms="var(--durationUltraFast)",ao="var(--durationFaster)";var Ls="var(--durationNormal)",vn="var(--durationGentle)",_s="var(--durationSlow)",xn="var(--durationSlower)",so="var(--durationUltraSlow)",js="var(--curveAccelerateMax)",ht="var(--curveAccelerateMid)",Vs="var(--curveAccelerateMin)",ar="var(--curveDecelerateMax)",ft="var(--curveDecelerateMid)",Ws="var(--curveDecelerateMin)",Gs="var(--curveEasyEaseMax)",Dt="var(--curveEasyEase)",sr="var(--curveLinear)";var ot={fastOutSlowInMax:ar,fastOutSlowInMid:ft,fastOutSlowInMin:Ws,slowOutFastInMax:js,slowOutFastInMid:ht,slowOutFastInMin:Vs,fastEase:Gs,normalEase:Dt,nullEasing:sr},Us=v`
  ${I("inline-grid")} :host {
    position: relative;
    place-items: center;
    place-content: center;
    grid-template: 1fr / 1fr;
    flex-shrink: 0;
    width: 32px;
    height: 32px;
    font-family: ${$};
    font-weight: ${H};
    font-size: ${ie};
    border-radius: ${ce};
    color: ${_};
    background-color: ${ji};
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
    border-radius: ${ce};
  }

  ::slotted([slot='badge']) {
    position: absolute;
    bottom: 0;
    right: 0;
    box-shadow: 0 0 0 ${O} ${R};
  }

  :host([size='64']) ::slotted([slot='badge']),
  :host([size='72']) ::slotted([slot='badge']),
  :host([size='96']) ::slotted([slot='badge']),
  :host([size='120']) ::slotted([slot='badge']),
  :host([size='128']) ::slotted([slot='badge']) {
    box-shadow: 0 0 0 ${ee} ${R};
  }

  :host([size='16']),
  :host([size='20']),
  :host([size='24']) {
    font-size: ${ut};
    font-weight: ${de};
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
    font-size: ${K};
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
    font-size: ${Ce};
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
    font-size: ${tr};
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
    font-size: ${or};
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
    border-radius: ${j};
  }

  :host([shape='square'][size='20']),
  :host([shape='square'][size='24']) {
    border-radius: ${ge};
  }

  :host([shape='square'][size='56']),
  :host([shape='square'][size='64']),
  :host([shape='square'][size='72']) {
    border-radius: ${er};
  }
  :host([shape='square'][size='96']),
  :host([shape='square'][size='120']),
  :host([shape='square'][size='128']) {
    border-radius: ${xs};
  }

  :host([data-color='brand']) {
    color: ${Ho};
    background-color: ${hn};
  }

  :host([data-color='dark-red']) {
    color: ${za};
    background-color: ${Oa};
  }

  :host([data-color='cranberry']) {
    color: ${Ca};
    background-color: ${Aa};
  }

  :host([data-color='red']) {
    color: ${ra};
    background-color: ${ea};
  }

  :host([data-color='pumpkin']) {
    color: ${ls};
    background-color: ${ss};
  }

  :host([data-color='peach']) {
    color: ${es};
    background-color: ${Za};
  }

  :host([data-color='marigold']) {
    color: ${ma};
    background-color: ${ga};
  }

  :host([data-color='gold']) {
    color: ${Ha};
    background-color: ${Ra};
  }

  :host([data-color='brass']) {
    color: ${wa};
    background-color: ${Ba};
  }

  :host([data-color='brown']) {
    color: ${Pa};
    background-color: ${$a};
  }

  :host([data-color='forest']) {
    color: ${Da};
    background-color: ${Ea};
  }

  :host([data-color='seafoam']) {
    color: ${fs};
    background-color: ${hs};
  }

  :host([data-color='dark-green']) {
    color: ${Ia};
    background-color: ${Ta};
  }

  :host([data-color='light-teal']) {
    color: ${Wa};
    background-color: ${Va};
  }

  :host([data-color='teal']) {
    color: ${vs};
    background-color: ${bs};
  }

  :host([data-color='steel']) {
    color: ${ms};
    background-color: ${gs};
  }

  :host([data-color='blue']) {
    color: ${Sa};
    background-color: ${ka};
  }

  :host([data-color='royal-blue']) {
    color: ${ps};
    background-color: ${us};
  }

  :host([data-color='cornflower']) {
    color: ${Na};
    background-color: ${Fa};
  }

  :host([data-color='navy']) {
    color: ${Qa};
    background-color: ${Ja};
  }

  :host([data-color='lavender']) {
    color: ${ja};
    background-color: ${_a};
  }

  :host([data-color='purple']) {
    color: ${ds};
    background-color: ${cs};
  }

  :host([data-color='grape']) {
    color: ${La};
    background-color: ${Ma};
  }

  :host([data-color='lilac']) {
    color: ${Ua};
    background-color: ${Ga};
  }

  :host([data-color='pink']) {
    color: ${os};
    background-color: ${ts};
  }

  :host([data-color='magenta']) {
    color: ${qa};
    background-color: ${Xa};
  }

  :host([data-color='plum']) {
    color: ${as};
    background-color: ${is};
  }

  :host([data-color='beige']) {
    color: ${ya};
    background-color: ${xa};
  }

  :host([data-color='mink']) {
    color: ${Ya};
    background-color: ${Ka};
  }

  :host([data-color='platinum']) {
    color: ${ns};
    background-color: ${rs};
  }

  :host([data-color='anchor']) {
    color: ${va};
    background-color: ${ba};
  }

  :host([active]) {
    /* Work-around for text pixel snapping at the end of the animation */
    transform: perspective(1px);
    transition-property: transform, opacity;
    transition-duration: ${so}, ${ao};
    transition-delay: ${ot.fastEase}, ${ot.nullEasing};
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
    transition-duration: ${so}, ${xn};
    transition-delay: ${ot.fastEase}, ${ot.nullEasing};
  }
  :host([active])::before {
    box-shadow: ${Ts};
    border-style: solid;
    border-color: ${hn};
  }

  :host([active][appearance='shadow'])::before {
    border-style: none;
    border-color: none;
  }

  :host([active]:not([appearance='shadow']))::before {
    margin: calc(-2 * ${ee});
    border-width: ${ee};
  }

  :host([size='56'][active]:not([appearance='shadow']))::before,
  :host([size='64'][active]:not([appearance='shadow']))::before {
    margin: calc(-2 * ${te});
    border-width: ${te};
  }

  :host([size='72'][active]:not([appearance='shadow']))::before,
  :host([size='96'][active]:not([appearance='shadow']))::before,
  :host([size='120'][active]:not([appearance='shadow']))::before,
  :host([size='128'][active]:not([appearance='shadow']))::before {
    margin: calc(-2 * ${io});
    border-width: ${io};
  }

  :host([size='20'][active][appearance])::before,
  :host([size='24'][active][appearance])::before,
  :host([size='28'][active][appearance])::before {
    box-shadow: ${nr};
  }

  :host([size='56'][active][appearance])::before,
  :host([size='64'][active][appearance])::before {
    box-shadow: ${ir};
  }

  :host([size='72'][active][appearance])::before,
  :host([size='96'][active][appearance])::before,
  :host([size='120'][active][appearance])::before,
  :host([size='128'][active][appearance])::before {
    box-shadow: ${Is};
  }

  :host([active][appearance='ring'])::before {
    box-shadow: none;
  }

  :host([active='inactive']) {
    opacity: 0.8;
    transform: scale(0.875);
    transition-property: transform, opacity;
    transition-duration: ${so}, ${ao};
    transition-delay: ${ot.fastOutSlowInMin}, ${ot.nullEasing};
  }

  :host([active='inactive'])::before {
    margin: 0;
    opacity: 0;
    transition-property: margin, opacity;
    transition-duration: ${so}, ${xn};
    transition-delay: ${ot.fastOutSlowInMin}, ${ot.nullEasing};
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
`;var Fd=w`<svg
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
</svg>`;function Nd(){return w`
    <slot class="default-slot" ${Ne("slottedDefaults")} ${W("defaultSlot")}></slot>
    <span class="monogram" ${W("monogram")}>${t=>t.initials}</span>
    ${Fd}
    <slot name="badge"></slot>
  `}var Xs=Nd();var qs={name:An,registry:b.registry,styles:Us,template:Xs};function u(t,e,o,r){var n=arguments.length,i=n<3?e:r===null?r=Object.getOwnPropertyDescriptor(e,o):r,a;if(typeof Reflect=="object"&&typeof Reflect.decorate=="function")i=Reflect.decorate(t,e,o,r);else for(var s=t.length-1;s>=0;s--)(a=t[s])&&(i=(n<3?a(i):n>3?a(e,o,i):a(e,o))||i);return n>3&&i&&Object.defineProperty(e,o,i),i}var Ad=/[\(\[\{][^\)\]\}]*[\)\]\}]/g,Cd=/[\0-\u001F\!-/:-@\[-`\{-\u00BF\u0250-\u036F\uD800-\uFFFF]/g,Td=/^(?:\d[\d\s]*\d|\d[\d\s]*(?:ext|x)\s*\d+)$/i,Id=/\s+/g,Od=/[\u0600-\u06FF\u0750-\u077F\u08A0-\u08FF\u1100-\u11FF\u3130-\u318F\uA960-\uA97F\uAC00-\uD7AF\uD7B0-\uD7FF\u3040-\u309F\u30A0-\u30FF\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF]|[\uD840-\uD869][\uDC00-\uDED6]/;function zd(t,e,o){let r="",n=t.split(" ");return n.length!==0&&(r+=n[0].charAt(0).toUpperCase()),o||(n.length===2?r+=n[1].charAt(0).toUpperCase():n.length===3&&(r+=n[2].charAt(0).toUpperCase())),e&&r.length>1?r.charAt(1)+r.charAt(0):r}function Ed(t){return t=t.replace(Ad,""),t=t.replace(Cd,""),t=t.replace(Id," "),t=t.trim(),t}function lr(t,e,o){return!t||(t=Ed(t),Od.test(t)||!o?.allowPhoneInitials&&Td.test(t))?"":zd(t,e,o?.firstInitialOnly)}var _e=class extends N{defaultSlotChanged(){if(!CSS.supports("selector(:has-slotted)")){let e=this.defaultSlot.assignedElements();this.defaultSlot.classList.toggle("has-slotted",e.length>0)}E.enqueue(()=>{this.cleanupSlottedContent()})}monogramChanged(){this.updateMonogram()}slottedDefaultsChanged(){this.defaultSlot&&this.cleanupSlottedContent()}nameChanged(){this.updateMonogram()}initialsChanged(){this.updateMonogram()}constructor(){super(),this.slottedDefaults=[],this.elementInternals=this.attachInternals(),this.elementInternals.role="img"}generateInitials(){return this.initials||lr(this.name,window.getComputedStyle(this).direction==="rtl")}updateMonogram(){this.monogram&&(this.monogram.textContent=this.generateInitials()??"")}cleanupSlottedContent(){this.normalize(),CSS.supports("selector(:has-slotted)")||this.defaultSlot.classList.toggle("has-slotted",!!this.slottedDefaults.length),this.innerText.trim()||this.slottedDefaults.forEach(e=>{e.nodeType===Node.TEXT_NODE&&e.remove()})}};u([P],_e.prototype,"defaultSlot",void 0);u([P],_e.prototype,"monogram",void 0);u([P],_e.prototype,"slottedDefaults",void 0);u([g],_e.prototype,"name",void 0);u([g],_e.prototype,"initials",void 0);var gt=class t extends _e{handleChange(e,o){switch(o){case"color":case"colorId":this.generateColor();break;default:break}}generateInitials(){if(!this.name&&!this.initials)return;let e=this.size??32;return this.initials||lr(this.name,window.getComputedStyle(this).direction==="rtl",{firstInitialOnly:e<=16})}generateColor(){let e=this.color===Or.colorful,o=this.currentColor;this.currentColor=e&&this.colorId?this.colorId:e?t.colors[Dd(this.name??"")%t.colors.length]:this.color??Or.neutral,this.setAttribute("data-color",this.currentColor)}static{this.colors=Object.values(Ir)}connectedCallback(){super.connectedCallback(),S.getNotifier(this).subscribe(this),this.generateColor()}disconnectedCallback(){super.disconnectedCallback(),S.getNotifier(this).unsubscribe(this)}};u([g({converter:wt})],gt.prototype,"size",void 0);u([g],gt.prototype,"color",void 0);u([g({attribute:"color-id"})],gt.prototype,"colorId",void 0);var Dd=t=>{let e=0;for(let o=t.length-1;o>=0;o--){let r=t.charCodeAt(o),n=o%8;e^=(r<<n)+(r>>8-n)}return e};gt.define(qs);var Ks=`${b.prefix}-badge`;var cr=v.partial`
  ${I("inline-flex")} :host {
    position: relative;
    box-sizing: border-box;
    align-items: center;
    justify-content: center;
    font-family: ${$};
    font-weight: ${H};
    font-size: ${K};
    line-height: ${ae};
    min-width: 20px;
    height: 20px;
    padding-inline: calc(${Me} + ${Se});
    border-radius: ${ce};
    border-color: ${q};
    background-color: ${Vo};
    color: ${Re};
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
`,dr=v.partial`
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
    font-size: ${ut};
    line-height: ${no};
    padding-inline: calc(${Se} + ${Se});
  }
  :host([size='small']) ::slotted(svg) {
    font-size: 12px;
  }
  :host([size='large']) {
    min-width: 24px;
    height: 24px;
    font-size: ${K};
    line-height: ${ae};
    padding-inline: calc(${Me} + ${Se});
  }
  :host([size='large']) ::slotted(svg) {
    font-size: 16px;
  }
  :host([size='extra-large']) {
    min-width: 32px;
    height: 32px;
    font-size: ${K};
    line-height: ${ae};
    padding-inline: calc(${me} + ${Se});
  }
  :host([size='extra-large']) ::slotted(svg) {
    font-size: 20px;
  }
`,ur=v.partial`
  :host([color='danger']) {
    background-color: ${ta};
    color: ${Re};
  }

  :host([color='important']) {
    background-color: ${X};
    color: ${R};
  }

  :host([color='informative']) {
    background-color: ${_i};
    color: ${_};
  }

  :host([color='severe']) {
    background-color: ${da};
    color: ${Re};
  }

  :host([color='subtle']) {
    background-color: ${R};
    color: ${X};
  }

  :host([color='success']) {
    background-color: ${na};
    color: ${Re};
  }

  :host([color='warning']) {
    background-color: ${ha};
    color: ${Mi};
  }
`,pr=v.partial`
  :host([appearance='ghost']) {
    color: ${oo};
    background-color: initial;
  }

  :host([appearance='ghost'][color='danger']) {
    color: ${gn};
  }

  :host([appearance='ghost'][color='important']) {
    color: ${X};
  }

  :host([appearance='ghost'][color='informative']) {
    color: ${_};
  }

  :host([appearance='ghost'][color='severe']) {
    color: ${mn};
  }

  :host([appearance='ghost'][color='subtle']) {
    color: ${Ro};
  }

  :host([appearance='ghost'][color='success']) {
    color: ${ca};
  }

  :host([appearance='ghost'][color='warning']) {
    color: ${Zo};
  }
`,Ys=v.partial`
  :host([appearance='outline']) {
    border-color: currentColor;
    color: ${oo};
    background-color: initial;
  }

  :host([appearance='outline'][color='danger']) {
    color: ${gn};
  }

  :host([appearance='outline'][color='important']) {
    color: ${_};
    border-color: ${Ct};
  }

  :host([appearance='outline'][color='informative']) {
    color: ${_};
    border-color: ${Tt};
  }

  :host([appearance='outline'][color='severe']) {
    color: ${mn};
  }

  :host([appearance='outline'][color='subtle']) {
    color: ${Ho};
  }

  :host([appearance='outline'][color='success']) {
    color: ${la};
  }

  :host([appearance='outline'][color='warning']) {
    color: ${Zo};
  }
`,Js=v.partial`
  :host([appearance='tint']) {
    background-color: ${Ki};
    color: ${Hi};
    border-color: ${Uo};
  }

  :host([appearance='tint'][color='danger']) {
    background-color: ${qo};
    color: ${oa};
    border-color: ${Ko};
  }

  :host([appearance='tint'][color='important']) {
    background-color: ${_};
    color: ${R};
    border-color: ${q};
  }

  :host([appearance='tint'][color='informative']) {
    background-color: ${Li};
    color: ${_};
    border-color: ${Tt};
  }

  :host([appearance='tint'][color='severe']) {
    background-color: ${Jo};
    color: ${ua};
    border-color: ${Qo};
  }

  :host([appearance='tint'][color='subtle']) {
    background-color: ${R};
    color: ${_};
    border-color: ${Tt};
  }

  :host([appearance='tint'][color='success']) {
    background-color: ${Yo};
    color: ${sa};
    border-color: ${aa};
  }

  :host([appearance='tint'][color='warning']) {
    background-color: ${pa};
    color: ${Zo};
    border-color: ${fa};
  }
`;var Qs=v`
  :host([shape='square']) {
    border-radius: ${Ot};
  }

  :host([shape='rounded']) {
    border-radius: ${j};
  }

  :host([shape='rounded']:is([size='tiny'], [size='extra-small'], [size='small'])) {
    border-radius: ${ge};
  }

  ${Js}
  ${Ys}
  ${pr}
  ${ur}
  ${dr}
  ${cr}

  @media (forced-colors: active) {
    :host,
    :host([appearance='outline']),
    :host([appearance='tint']) {
      border-color: CanvasText;
    }
  }
`;function je(t){return t?typeof t=="string"?new ye(t):"inline"in t?t.inline():t:ye.empty}var Ie=class{};function rt(t){return w` <slot name="end" ${W("end")}>${je(t.end)}</slot> `.inline()}function Oe(t){return w` <slot name="start" ${W("start")}>${je(t.start)}</slot> `.inline()}function Rd(t={}){return w`
    ${Oe(t)}
    <slot>${je(t.defaultContent)}</slot>
    ${rt(t)}
  `}var Zs=Rd();var el={name:Ks,registry:b.registry,styles:Qs,template:Zs};function nt(t,...e){let o=Bt.locate(t);e.forEach(r=>{Object.getOwnPropertyNames(r.prototype).forEach(i=>{i!=="constructor"&&Object.defineProperty(t.prototype,i,Object.getOwnPropertyDescriptor(r.prototype,i))}),Bt.locate(r).forEach(i=>o.push(i))})}var lo=class extends N{};nt(lo,Ie);lo.define(el);var co={submit:"submit",reset:"reset",button:"button"};var tl=`${b.prefix}-button`;var Hd=v`
  ${I("inline-flex")}

  :host {
    --icon-spacing: ${me};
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
    background-color: ${R};
    color: ${X};
    border: ${O} solid ${et};
    padding: 0 ${ue};
    min-width: 96px;
    border-radius: ${j};
    font-size: ${ie};
    font-family: ${$};
    font-weight: ${H};
    line-height: ${Z};
    transition-duration: ${ao};
    transition-property: background, border, color;
    transition-timing-function: ${Dt};
    cursor: pointer;
    user-select: none;
  }

  .content {
    display: inherit;
  }

  :host(:hover) {
    background-color: ${Mo};
    color: ${zo};
    border-color: ${dt};
  }

  :host(:hover:active) {
    background-color: ${Lo};
    border-color: ${Wo};
    color: ${Ei};
    outline-style: none;
  }

  :host(:focus-visible) {
    border-color: ${q};
    outline: ${ee} solid ${q};
    box-shadow: ${nr}, 0 0 0 2px ${He};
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
    --icon-spacing: ${Me};
    min-height: 24px;
    min-width: 64px;
    padding: 0 ${tt};
    border-radius: ${ge};
    font-size: ${K};
    line-height: ${ae};
    font-weight: ${de};
  }

  :host([size='small'][icon-only]) {
    min-width: 24px;
    max-width: 24px;
  }

  :host([size='large']) {
    min-height: 40px;
    border-radius: ${er};
    padding: 0 ${zs};
    font-size: ${Ce};
    line-height: ${Te};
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
    border-radius: ${ce};
  }

  :host(:is([shape='square'], [shape='square']:focus-visible)) {
    border-radius: ${Ot};
  }

  :host([appearance='primary']) {
    background-color: ${Vo};
    color: ${Re};
    border-color: transparent;
  }

  :host([appearance='primary']:hover) {
    background-color: ${Wi};
  }

  :host([appearance='primary']:is(:hover, :hover:active):not(:focus-visible)) {
    border-color: transparent;
  }

  :host([appearance='primary']:is(:hover, :hover:active)) {
    color: ${Re};
  }

  :host([appearance='primary']:hover:active) {
    background-color: ${Gi};
  }

  :host([appearance='primary']:focus-visible) {
    border-color: ${Re};
    box-shadow: ${Cs}, 0 0 0 2px ${He};
  }

  :host([appearance='outline']) {
    background-color: ${Ze};
  }

  :host([appearance='outline']:hover) {
    background-color: ${dn};
  }

  :host([appearance='outline']:hover:active) {
    background-color: ${un};
  }

  :host([appearance='subtle']) {
    background-color: ${Vi};
    color: ${ke};
    border-color: transparent;
  }

  :host([appearance='subtle']:hover) {
    background-color: ${jo};
    color: ${Eo};
    border-color: transparent;
  }

  :host([appearance='subtle']:hover:active) {
    background-color: ${ro};
    color: ${Do};
    border-color: transparent;
  }

  :host([appearance='subtle']:hover) ::slotted(svg) {
    fill: ${ln};
  }

  :host([appearance='subtle']:hover:active) ::slotted(svg) {
    fill: ${cn};
  }

  :host([appearance='transparent']) {
    background-color: ${Ze};
    color: ${ke};
  }

  :host([appearance='transparent']:hover) {
    background-color: ${dn};
    color: ${ln};
  }

  :host([appearance='transparent']:hover:active) {
    background-color: ${un};
    color: ${cn};
  }

  :host(:is([appearance='transparent'], [appearance='transparent']:is(:hover, :active))) {
    border-color: transparent;
  }
`,ol=v`
  ${Hd}

  :host(:is(:disabled, [disabled], [disabled-focusable], [appearance]:disabled, [appearance][disabled], [appearance][disabled-focusable])),
  :host(:is(:disabled, [disabled], [disabled-focusable], [appearance]:disabled, [appearance][disabled], [appearance][disabled-focusable]):hover),
  :host(:is(:disabled, [disabled], [disabled-focusable], [appearance]:disabled, [appearance][disabled], [appearance][disabled-focusable]):hover:active) {
    background-color: ${At};
    border-color: ${It};
    color: ${G};
    cursor: not-allowed;
  }

  :host([appearance='primary']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='primary']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    border-color: transparent;
  }

  :host([appearance='outline']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='outline']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    background-color: ${Ze};
  }

  :host([appearance='subtle']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='subtle']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    background-color: ${Ze};
    border-color: transparent;
  }

  :host([appearance='transparent']:is(:disabled, [disabled], [disabled-focusable])),
  :host([appearance='transparent']:is(:disabled, [disabled], [disabled-focusable]):is(:hover, :hover:active)) {
    border-color: transparent;
    background-color: ${Ze};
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
`;function Md(t={}){return w`
    <template
      @click="${(e,o)=>e.clickHandler(o.event)}"
      @keypress="${(e,o)=>e.keypressHandler(o.event)}"
    >
      ${Oe(t)}
      <span class="content" part="content">
        <slot ${Ne("defaultSlottedContent")}></slot>
      </span>
      ${rt(t)}
    </template>
  `}var rl=Md();var nl={name:tl,registry:b.registry,styles:ol,template:rl};function Rt(t){let e=t.ownerDocument;t?.isConnected&&t?.hasAttribute("autofocus")&&t?.checkVisibility?.({contentVisibilityAuto:!0,visibilityProperty:!0})&&[null,t,e.body,e.documentElement].includes(e.activeElement)&&E.enqueue(()=>{t.focus()})}var Y=class extends N{disabledChanged(){this.setTabIndex()}disabledFocusableChanged(e,o){this.elementInternals&&(this.elementInternals.ariaDisabled=`${!!o}`)}get form(){return this.elementInternals.form}static{this.formAssociated=!0}get labels(){return Object.freeze(Array.from(this.elementInternals.labels))}typeChanged(e,o){o!==co.submit&&(this.formSubmissionFallbackControl?.remove(),this.shadowRoot?.querySelector('slot[name="internal"]')?.remove())}clickHandler(e){if(e&&this.disabledFocusable){e.stopImmediatePropagation();return}return this.press(),!0}connectedCallback(){super.connectedCallback(),this.elementInternals.ariaDisabled=`${!!this.disabledFocusable}`,this.setTabIndex(),Rt(this)}constructor(){super(),this.disabledFocusable=!1,this.elementInternals=this.attachInternals(),this.elementInternals.role="button"}createAndInsertFormSubmissionFallbackControl(){let e=this.formSubmissionFallbackControlSlot??document.createElement("slot");e.setAttribute("name","internal"),this.shadowRoot?.appendChild(e),this.formSubmissionFallbackControlSlot=e;let o=this.formSubmissionFallbackControl??document.createElement("button");o.style.display="none",o.setAttribute("type","submit"),o.setAttribute("slot","internal"),this.formNoValidate&&o.toggleAttribute("formnovalidate",!0),this.elementInternals.form?.id&&o.setAttribute("form",this.elementInternals.form.id),this.name&&o.setAttribute("name",this.name),this.value&&o.setAttribute("value",this.value),this.formAction&&o.setAttribute("formaction",this.formAction??""),this.formEnctype&&o.setAttribute("formenctype",this.formEnctype??""),this.formMethod&&o.setAttribute("formmethod",this.formMethod??""),this.formTarget&&o.setAttribute("formtarget",this.formTarget??""),this.append(o),this.formSubmissionFallbackControl=o}formDisabledCallback(e){this.disabled=e}keypressHandler(e){if(e&&this.disabledFocusable){e.stopImmediatePropagation();return}if(e.key==="Enter"||e.key===" "){this.click();return}return!0}press(){switch(this.type){case co.reset:{this.resetForm();break}case co.submit:{this.submitForm();break}}}resetForm(){this.elementInternals.form?.reset()}setTabIndex(){if(this.disabled){this.removeAttribute("tabindex");return}this.tabIndex=Number(this.getAttribute("tabindex")??0)<0?-1:0}submitForm(){if(!(!this.elementInternals.form||this.disabled||this.type!==co.submit)){if(!this.name&&!this.formAction&&!this.formEnctype&&!this.formAttribute&&!this.formMethod&&!this.formNoValidate&&!this.formTarget){this.elementInternals.form.requestSubmit();return}try{this.elementInternals.setFormValue(this.value??""),this.elementInternals.form.requestSubmit(this)}catch{this.createAndInsertFormSubmissionFallbackControl(),this.elementInternals.setFormValue(null),this.elementInternals.form.requestSubmit(this.formSubmissionFallbackControl)}}}};u([P],Y.prototype,"defaultSlottedContent",void 0);u([g({mode:"boolean"})],Y.prototype,"disabled",void 0);u([g({attribute:"disabled-focusable",mode:"boolean"})],Y.prototype,"disabledFocusable",void 0);u([g({attribute:"formaction"})],Y.prototype,"formAction",void 0);u([g({attribute:"form"})],Y.prototype,"formAttribute",void 0);u([g({attribute:"formenctype"})],Y.prototype,"formEnctype",void 0);u([g({attribute:"formmethod"})],Y.prototype,"formMethod",void 0);u([g({attribute:"formnovalidate",mode:"boolean"})],Y.prototype,"formNoValidate",void 0);u([g({attribute:"formtarget"})],Y.prototype,"formTarget",void 0);u([g],Y.prototype,"name",void 0);u([g],Y.prototype,"type",void 0);u([g],Y.prototype,"value",void 0);var uo=class extends Y{};nt(uo,Ie);uo.define(nl);var il=`${b.prefix}-counter-badge`;var al=v`
  :host([shape='rounded']) {
    border-radius: ${j};
  }

  :host([shape='rounded']:is([size='tiny'], [size='extra-small'], [size='small'])) {
    border-radius: ${ge};
  }

  ${dr}
  ${ur}
  ${pr}
  ${cr}

  :host(:is([dot], [dot][appearance][size])) {
    min-width: auto;
    width: 6px;
    height: 6px;
    padding: 0;
  }
`;function Ld(t={}){return w`
    ${Oe(t)}
    <span>${e=>e.displayValue}</span>
    ${rt(t)}
  `}var sl=Ld();var ll={name:il,registry:b.registry,styles:al,template:sl};var Ve=class extends N{constructor(){super(...arguments),this.elementInternals=this.attachInternals(),this.count=0,this.overflowCount=99,this.showZero=!1,this.dot=!1}get displayValue(){let e=this.count??0;return!this.showZero&&e===0||this.dot?"":this.overflowCount>0&&e>this.overflowCount?`${this.overflowCount}+`:`${e}`}};u([g({converter:wt})],Ve.prototype,"count",void 0);u([g({attribute:"overflow-count",converter:wt})],Ve.prototype,"overflowCount",void 0);u([g({attribute:"show-zero",mode:"boolean"})],Ve.prototype,"showZero",void 0);u([g({mode:"boolean"})],Ve.prototype,"dot",void 0);u([fe],Ve.prototype,"displayValue",null);var We=class extends Ve{};u([g],We.prototype,"appearance",void 0);u([g],We.prototype,"color",void 0);u([g],We.prototype,"shape",void 0);u([g],We.prototype,"size",void 0);nt(We,Ie);We.define(ll);var hr={horizontal:"horizontal",vertical:"vertical"};var Ht={separator:"separator",presentation:"presentation"},yn=hr;var cl=`${b.prefix}-divider`;var dl=v`
  ${I("flex")}

  :host {
    --_vertical-min-height: 10px;

    contain: content;
  }

  :host::after,
  :host::before {
    align-self: center;
    background: ${Tt};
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
    color: ${ke};
    font-family: ${$};
    font-size: ${K};
    font-weight: ${de};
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
    background: ${et};
  }
  :host([appearance='strong']) ::slotted(*) {
    color: ${X};
  }
  :host([appearance='brand'])::before,
  :host([appearance='brand'])::after {
    background: ${Go};
  }
  :host([appearance='brand']) ::slotted(*) {
    color: ${oo};
  }
  :host([appearance='subtle'])::before,
  :host([appearance='subtle'])::after {
    background: ${Qi};
  }
  :host([appearance='subtle']) ::slotted(*) {
    color: ${_};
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
`;function _d(){return w`<slot></slot>`}var ul=_d();var pl={name:cl,registry:b.registry,styles:dl,template:ul};var kn=CSS.supports("anchor-name: --a"),Im="anchor"in HTMLElement.prototype,Sn=CSS.supports("selector(:state(g))");var hl=new Map;function A(t){return hl.get(t)??hl.set(t,Sn?`:state(${t})`:`[state--${t}]`).get(t)}function V(t,e,o){if(!(!e||!t)){if(!Sn){t.shadowRoot.host.toggleAttribute(`state--${e}`,o);return}if(o??!t.states.has(e)){t.states.add(e);return}t.states.delete(e)}}var Bn=new WeakMap;function jd(t,e){if(!t||!e)return!1;if(Bn.has(t))return Bn.get(t).has(e);let o=new Set(Object.values(t));return Bn.set(t,o),o.has(e)}function fr(t,e="",o="",r,n=""){V(t,`${n}${e}`,!1),(!r||jd(r,o))&&V(t,`${n}${o}`,!0)}var Mt=class extends N{constructor(){super(...arguments),this.elementInternals=this.attachInternals()}connectedCallback(){super.connectedCallback(),this.elementInternals.role=this.role??Ht.separator,this.role!==Ht.presentation&&(this.elementInternals.ariaOrientation=this.orientation??yn.horizontal)}roleChanged(e,o){this.$fastController.isConnected&&(this.elementInternals.role=`${o??Ht.separator}`),o===Ht.presentation&&(this.elementInternals.ariaOrientation=null)}orientationChanged(e,o){this.elementInternals.ariaOrientation=this.role!==Ht.presentation?o??null:null,fr(this.elementInternals,e,o,yn)}};u([g],Mt.prototype,"role",void 0);u([g],Mt.prototype,"orientation",void 0);var gr=class extends Mt{};gr.define(pl);var Lt={nonModal:"non-modal",modal:"modal",inline:"inline"},fl=`${b.prefix}-drawer`;var gl=v`
  ${I("block")}

  :host {
    --dialog-backdrop: ${pn};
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
    background: ${R};
    border-radius: 0;
    border: ${O} solid ${q};
    border-inline-end-color: ${q};
    border-inline-start-color: var(--drawer-separator, ${q});
    box-shadow: ${Os};
    box-sizing: border-box;
    color: ${X};
    font-family: ${$};
    font-size: ${ie};
    font-weight: ${de};
    height: 100%;
    line-height: ${Z};
    margin-inline-end: auto;
    margin-inline-start: 0;
    max-height: 100vh;
    max-width: calc(100vw - ${Ds});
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
        transition-duration: ${vn};
        transition-timing-function: ${ft};
      }

      /* Exit styles for dialog */
      :host dialog:not([open]) {
        transform: translateX(-100%);
        transition-timing-function: ${ht};
      }
      :host([position='end']) dialog:not([open]) {
        transform: translateX(100%);
        transition-timing-function: ${ht};
      }

      dialog[open] {
        transform: translateX(0);
      }

      dialog::backdrop {
        transition: display allow-discrete, opacity, overlay allow-discrete, scale;
        transition-duration: ${vn};
        transition-timing-function: ${ft};
        background: var(--dialog-backdrop, ${pn});
        opacity: 0;
      }

      dialog[open]::backdrop {
        opacity: 1;
      }

      dialog::backdrop {
        transition-timing-function: ${sr};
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
`;function Vd(){return w`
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
      ${W("dialog")}
    >
      <slot></slot>
    </dialog>
  `}var ml=Vd();var bl={name:fl,registry:b.registry,styles:gl,template:ml};var se=class extends N{constructor(){super(...arguments),this.emitToggle=()=>{this.$emit("toggle",{oldState:this.dialog.open?"closed":"open",newState:this.dialog.open?"open":"closed"})},this.emitBeforeToggle=()=>{this.$emit("beforetoggle",{oldState:this.dialog.open?"open":"closed",newState:this.dialog.open?"closed":"open"})}}get dialogDescribedby(){if(this.dialog)return this.ariaDescribedby}get dialogLabel(){if(this.dialog)return this.ariaLabel}get dialogLabelledby(){if(this.dialog)return this.ariaLabelledby}get dialogModal(){if(this.dialog&&this.type===Lt.modal)return!0}get dialogRole(){return this.dialog&&this.type===Lt.modal?"dialog":this.role}connectedCallback(){super.connectedCallback(),E.enqueue(()=>{this.type=this.type??Lt.modal})}show(){E.enqueue(()=>{this.emitBeforeToggle(),this.type===Lt.inline||this.type===Lt.nonModal?this.dialog.show():this.dialog.showModal(),this.querySelector("[autofocus]")?.focus?.(),this.emitToggle()})}hide(){this.emitBeforeToggle(),this.dialog.close(),this.emitToggle()}clickHandler(e){return this.dialog.open&&e.target===this.dialog&&this.hide(),!0}cancelHandler(){this.hide()}};u([g],se.prototype,"type",void 0);u([g({attribute:"aria-labelledby"})],se.prototype,"ariaLabelledby",void 0);u([g({attribute:"aria-describedby"})],se.prototype,"ariaDescribedby",void 0);u([P],se.prototype,"role",void 0);u([P],se.prototype,"dialog",void 0);u([fe],se.prototype,"dialogDescribedby",null);u([fe],se.prototype,"dialogLabel",null);u([fe],se.prototype,"dialogLabelledby",null);u([fe],se.prototype,"dialogModal",null);u([fe],se.prototype,"dialogRole",null);se.define(bl);var vl=`${b.prefix}-drawer-body`;var mr=v.partial`
  font-family: ${$};
  font-size: ${ie};
  line-height: ${Z};
  font-weight: ${de};
`,fb=v.partial`
  font-family: ${$};
  font-size: ${ie};
  line-height: ${Z};
  font-weight: ${H};
`,gb=v.partial`
  font-family: ${$};
  font-size: ${ie};
  line-height: ${Z};
  font-weight: ${rr};
`,xl=v.partial`
  font-family: ${$};
  font-size: ${Ce};
  line-height: ${Te};
  font-weight: ${de};
`,br=v.partial`
  font-family: ${$};
  font-size: ${K};
  line-height: ${ae};
  font-weight: ${de};
`,mb=v.partial`
  font-family: ${$};
  font-size: ${K};
  line-height: ${ae};
  font-weight: ${H};
`,bb=v.partial`
  font-family: ${$};
  font-size: ${K};
  line-height: ${ae};
  font-weight: ${rr};
`,vb=v.partial`
  font-family: ${$};
  font-size: ${ut};
  line-height: ${no};
  font-weight: ${de};
`,xb=v.partial`
  font-family: ${$};
  font-size: ${ut};
  line-height: ${no};
  font-weight: ${H};
`,yl=v.partial`
  font-family: ${$};
  font-size: ${tr};
  line-height: ${ws};
  font-weight: ${H};
`,yb=v.partial`
  font-family: ${$};
  font-size: ${Ce};
  line-height: ${Te};
  font-weight: ${H};
`,kb=v.partial`
  font-family: ${$};
  font-size: ${Ce};
  line-height: ${Te};
  font-weight: ${rr};
`,Sb=v.partial`
  font-family: ${$};
  font-size: ${ks};
  line-height: ${Fs};
  font-weight: ${H};
`,Bb=v.partial`
  font-family: ${$};
  font-size: ${ys};
  line-height: ${Ps};
  font-weight: ${H};
`,wb=v.partial`
  font-family: ${$};
  font-size: ${or};
  line-height: ${$s};
  font-weight: ${H};
`,$b=v.partial`
  font-family: ${$};
  font-size: ${Ss};
  line-height: ${Ns};
  font-weight: ${H};
`,Pb=v.partial`
  font-family: ${$};
  font-size: ${Bs};
  line-height: ${As};
  font-weight: ${H};
`;var kl=v`
  ${I("grid")}
  :host {
    box-sizing: border-box;
    grid-template-rows: min-content auto min-content;
    position: relative;
    height: 100%;
    padding: ${Es};
    max-height: 100svh;
  }
  .header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    ${yl}
  }

  .footer {
    display: flex;
    justify-content: flex-start;
    gap: ${ue};
  }

  ::slotted([slot='title']) {
    font: inherit;
    padding: 0;
    margin: 0;
  }
`;function Wd(){return w`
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
  `}var Sl=Wd();var Bl={name:vl,registry:b.registry,styles:kl,template:Sl};function wl(t,e="-dialog"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var _b=`${b.prefix}-dialog`;var vr=class extends N{clickHandler(e){if(!e.defaultPrevented){let o=this.parentElement;wl(o,"-drawer")&&o.hide()}return!0}};vr.define(Bl);var xr={combobox:"combobox",dropdown:"dropdown",select:"select"},$l=`${b.prefix}-dropdown`;var Jb=A("active"),Qb=A("bad-input"),Zb=A("checked"),ev=A("custom-error"),Pl=A("description"),tv=A("disabled"),le=":is([disabled], :disabled)",ov=A("error"),Fl=A("flip-block"),rv=A("focus-visible"),nv=A("has-message"),iv=A("indeterminate"),mt=A("multiple"),Nl=A("open"),av=A("pattern-mismatch"),Al=A("placeholder-shown"),sv=A("pressed"),lv=A("range-overflow"),cv=A("range-underflow"),dv=A("required"),yr=A("selected"),uv=A("step-mismatch"),pv=A("submenu"),hv=A("too-long"),fv=A("too-short"),gv=A("type-mismatch"),mv=A("user-invalid"),bv=A("valid"),vv=A("value-missing");var Cl=v`
  ${I("inline-flex")}

  :host {
    --_indicator-size: 20px;
    --_placeholder-color: ${Di};
    --_initial-display: attr(initial-display raw-string, attr(placeholder raw-string, none));

    box-sizing: border-box;
    color: ${X};
    cursor: pointer;
  }

  :host(${Al}) {
    color: var(--_placeholder-color);
  }

  .control {
    --control-border-color: ${et};
    appearance: none;
    background-color: ${R};
    border-radius: ${j};
    border: ${O} solid ${q};
    box-shadow: inset 0 0 0 ${O} var(--control-border-color);
    box-sizing: border-box;
    color: inherit;
    column-gap: ${Se};
    display: inline-grid;
    grid-template-columns: 1fr var(--_indicator-size);
    justify-content: space-between;
    min-width: 160px;
    overflow: hidden;
    padding: ${zt} ${Le};
    white-space: normal;
    position: relative;
    text-align: start;
    width: 100%;
    z-index: 1;
    ${mr}
  }

  :host([size='small']) .control {
    column-gap: ${Se};
    padding: ${bn} ${me};
    ${br}
  }

  :host([size='large']) .control {
    column-gap: ${tt};
    padding: ${pt} ${ue};
    ${xl}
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
    color: ${_};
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
    background-color: ${Ct};
    height: ${O};
  }

  .control::after {
    background-color: ${Ae};
    height: ${ee};
    scale: 0 1;
    transition: scale ${Ms} ${ft};
  }

  /**
  * focus-ring style uses lingering :focus-within selector due to platform limitations
  * TODO: Convert selector to \`:host(:has(:focus-visible)) .control\` when browser support increases
  * ISSUE: https://issues.chromium.org/issues/40062355
  */
  :host(:where(:focus-within)) .control {
    border-radius: ${j};
    box-shadow: inset 0 0 0 1px ${Xo};
    outline: ${ee} solid ${He};
  }

  :host(:where(${Nl}, :focus-within)) .control::after {
    scale: 1 1;
    transition-duration: ${Ls};
    transition-timing-function: ${ht};
  }

  :host([appearance='transparent']) .control {
    --control-border-color: ${fn};
    background-color: ${Ze};
    border-radius: ${Ot};
  }

  .control:hover {
    --control-border-color: ${dt};
  }

  .control:hover::before {
    background-color: ${Yi};
  }

  .control:hover::after {
    background-color: ${Xi};
  }

  .control:active {
    --control-border-color: ${Wo};
  }

  .control:active::before {
    background-color: ${Ji};
  }

  .control:active::after {
    background-color: ${qi};
  }

  :host([appearance='transparent']) .control:is(:hover, :active) {
    --control-border-color: ${fn};
  }

  :host([appearance='transparent']) .control:hover::after {
    background-color: ${Ae};
  }

  :host([appearance='filled-darker']) .control {
    background-color: ${_o};
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control {
    --control-border-color: ${q};
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control:is(:hover, :active) {
    --control-border-color: ${q};
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control::before {
    background-color: initial;
  }

  :host(:where([appearance='filled-lighter'], [appearance='filled-darker'])) .control:is(:hover, :active)::after {
    background-color: ${Ae};
  }

  :host(${le}),
  :host(${le}) ::slotted(:where(button, input)) {
    cursor: not-allowed;
  }

  :host(${le}) .control::before,
  :host(${le}) .control::after {
    content: none;
  }

  :host(${le}) .control:is(*, :active, :hover),
  :host(${le}) :where(slot[name='indicator'] > *, ::slotted([slot='indicator'])) {
    --control-border-color: ${It};
    background-color: ${At};
    color: ${G};
  }

  ::slotted(:not([slot]):not([popover])),
  ::slotted([popover]:not(:popover-open)) {
    display: none;
  }

  @supports not (anchor-name: --anchor) {
    :host {
      --listbox-max-height: 50vh;
      --margin-offset: calc(${Z} + (${zt} * 2) + ${O});
    }

    :host([size='small']) {
      --margin-offset: calc(${ae} + (${bn} * 2) + ${O});
    }

    :host([size='large']) {
      --margin-offset: calc(${Te} + (${pt} * 2) + ${O});
    }
  }

  @media (forced-colors: active) {
    :host(${le}) .control {
      border-color: GrayText;
    }
    :host(${le}) :where(slot[name='indicator'] > *, ::slotted([slot='indicator'])) {
      color: GrayText;
    }
  }
`;var Gd=w`
  <svg class="chevron-down-20-regular" aria-hidden="true" slot="indicator" viewBox="0 0 20 20" ${W("indicator")}>
    <path
      d="M15.85 7.65a.5.5 0 0 1 0 .7l-5.46 5.49a.55.55 0 0 1-.78 0L4.15 8.35a.5.5 0 1 1 .7-.7L10 12.8l5.15-5.16a.5.5 0 0 1 .7 0"
      fill="currentColor"
    />
  </svg>
`,Tl=w`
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
    ${W("control")}
  />
`,Il=w`
  <button
    aria-activedescendant="${t=>t.activeDescendant}"
    aria-controls="${t=>t.listbox?.id??null}"
    aria-expanded="${t=>t.open}"
    aria-haspopup="listbox"
    role="combobox"
    ?disabled="${t=>t.disabled}"
    type="button"
    slot="control"
    ${W("control")}
  >
    ${t=>t.displayValue}
  </button>
`;function Ud(t={}){return w`
    <template
      @click="${(e,o)=>e.clickHandler(o.event)}"
      @focusout="${(e,o)=>e.focusoutHandler(o.event)}"
      @keydown="${(e,o)=>e.keydownHandler(o.event)}"
      @mousedown="${(e,o)=>e.mousedownHandler(o.event)}"
    >
      <div class="control">
        <slot name="control" ${W("controlSlot")}></slot>
        <slot name="indicator" ${W("indicatorSlot")}>${je(t.indicator)}</slot>
      </div>
      <slot @slotchange="${(e,o)=>e.slotchangeHandler(o.event)}"></slot>
    </template>
  `}var Ol=Ud({indicator:Gd});var zl={name:$l,registry:b.registry,styles:Cl,template:Ol};function wn(t,e="-listbox"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var El=`${b.prefix}-listbox`;function Ge(t,e="-option"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var Dl=`${b.prefix}-option`;var Rl={ltr:"ltr",rtl:"rtl"},Hl=t=>t.closest("[dir]")?.dir==="rtl"?Rl.rtl:Rl.ltr;function $n(t){return t.closest("[lang]")?.lang??"en"}function Ml(t,e){if("requestIdleCallback"in globalThis)return globalThis.requestIdleCallback(t,e);let o=Date.now();return setTimeout(()=>{t({didTimeout:e?.timeout?Date.now()-o>=e.timeout:!1,timeRemaining:()=>0})},e?.timeout??1)}function bt(t,e,o){let r=o?.shallow??!1,n=o?.timeout??50,i=o?.idleCallback??!1,a=`${r?":scope > ":""}:not(:defined)`,s=l=>{if(t.querySelector(a)===null||l&&l.timeRemaining()<=0){i?Ml(e,{timeout:n}):e();return}Ml(s,{timeout:n})};s()}var Xd=0;function Be(t="id-"){let e=`${t}${Xd++}`;return document.getElementById(e)?Be(t):e}var D=class t extends N{static{this.elementIdentity="dropdown"}get activeDescendant(){if(this.open)return this.enabledOptions[this.activeIndex]?.id}activeIndexChanged(e,o){if(typeof o=="number"){let r=this.matches(":has(:focus-visible)")?o:-1;this.enabledOptions.forEach((n,i)=>{n.toggleAttribute("active",i===r)}),this.open&&this.enabledOptions[r]?.scrollIntoView({block:"nearest"})}}controlChanged(e,o){o&&(o.id=o.id||Be("input-"))}disabledChanged(e,o){this.listbox&&E.enqueue(()=>{this.options.forEach(r=>{r.disabled=r.disabledAttribute||this.disabled})})}get displayValue(){if(!this.$fastController.isConnected||!this.control||this.isCombobox&&this.multiple)return V(this.elementInternals,"placeholder-shown",!1),"";this.listFormatter=this.listFormatter??new Intl.ListFormat($n(this),{type:"conjunction",style:"narrow"});let e=this.listFormatter.format(this.selectedOptions.map(o=>o.text));return V(this.elementInternals,"placeholder-shown",!e),this.isCombobox?e:e||this.placeholder}listboxChanged(e,o){if(e&&S.getNotifier(this).unsubscribe(e),o){o.dropdown=this,o.popover="manual",o.tabIndex=-1;let r=S.getNotifier(this);if(r.subscribe(o),r.notify("multiple"),E.enqueue(()=>{this.options.forEach(n=>{n.disabled=n.disabledAttribute||this.disabled,n.name=this.name}),this.enabledOptions.filter(n=>n.defaultSelected).forEach((n,i)=>{n.selected=this.multiple||i===0}),this.setValidity()}),kn){let n=this.style.getPropertyValue("anchor-name")||Be("--dropdown-anchor-");this.style.setProperty("anchor-name",n),this.listbox.style.setProperty("position-anchor",n)}}}multipleChanged(e,o){this.elementInternals.ariaMultiSelectable=o?"true":"false",V(this.elementInternals,"multiple",o),this.value=null}nameChanged(e,o){this.listbox&&E.enqueue(()=>{this.options.forEach(r=>{r.name=o})})}openChanged(e,o){V(this.elementInternals,"open",o),this.elementInternals.ariaExpanded=o?"true":"false",this.activeIndex=this.selectedIndex??-1,kn||this.anchorPositionFallback(o)}typeChanged(e,o){this.$fastController.isConnected&&this.insertControl()}get enabledOptions(){return this.listbox?.enabledOptions??Array.from(this.querySelectorAll("*")).filter(e=>Ge(e)&&!e.disabled)}static{this.formAssociated=!0}get freeformOption(){return this.enabledOptions.find(e=>e.freeform)}get isCombobox(){return this.type===xr.combobox}get labels(){return Object.freeze(Array.from(this.elementInternals.labels))}get options(){return this.listbox?.options??Array.from(this.querySelectorAll("*")).filter(e=>Ge(e))}get selectedIndex(){return this.enabledOptions.findIndex(e=>e.selected)??-1}get selectedOptions(){return this.listbox?.selectedOptions??[]}get validationMessage(){if(this.elementInternals.validationMessage)return this.elementInternals.validationMessage;if(!this._validationFallbackMessage){let e=document.createElement("input");e.type="radio",e.name="validation-message-fallback",e.required=!0,e.checked=!1,this._validationFallbackMessage=e.validationMessage}return!this.disabled&&this.required&&this.listbox.selectedOptions.length===0?this._validationFallbackMessage:""}get validity(){return this.elementInternals.validity}get value(){return S.notify(this,"value"),this.enabledOptions.find(e=>e.selected)?.value??null}set value(e){this.multiple||(this.selectOption(this.enabledOptions.findIndex(o=>o.value===e)),S.track(this,"value"))}get willValidate(){return this.elementInternals.willValidate}changeHandler(e){if(this===e.target)return!0;let o=this.isCombobox?this.enabledOptions.findIndex(r=>r.text===this.control.value):this.enabledOptions.indexOf(e.target);return this.selectOption(o,!0),!0}checkValidity(){return this.elementInternals.checkValidity()}clickHandler(e){if(this.disabled)return;let o=e.target;if(this.focus(),(o===this.control||e.composedPath().includes(this.indicator))&&!this.isCombobox)return this.listbox.togglePopover(),!0;if(!this.open)return this.listbox.showPopover(),!0;if(Ge(o)){if(o.disabled)return;this.selectOption(this.enabledOptions.indexOf(o),!0),this.multiple||(this.isCombobox&&(this.control.value=o.text,this.updateFreeformOption()),this.listbox.hidePopover())}return!0}constructor(){super(),this.activeIndex=0,this.id=Be("dropdown-"),this.required=!1,this.type=xr.dropdown,this.repositionListbox=()=>{this.frameId&&cancelAnimationFrame(this.frameId),this.frameId=requestAnimationFrame(()=>{let e=this.getBoundingClientRect(),o=window.innerWidth-e.right,r=e.left;this.listbox.style.minWidth=`${e.width}px`,this.listbox.style.top=`${e.top}px`,r+e.width>window.innerWidth||Hl(this)==="rtl"&&o-e.width>0?(this.listbox.style.right=`${o}px`,this.listbox.style.left="unset"):(this.listbox.style.left=`${r}px`,this.listbox.style.right="unset")})},this.elementInternals=this.attachInternals(),this._insertingControl=!1,this.searchTimeoutMs=500,this.searchString="",this.elementInternals.role="presentation"}filterOptions(e,o=this.enabledOptions){return this.listCollator||(this.listCollator=new Intl.Collator($n(this),{usage:"search",sensitivity:"base"})),o.filter(r=>this.listCollator.compare(r.text.substring(0,Math.min(r.text.length,e.length)),e)===0)}focus(e){this.disabled||this.control.focus(e)}focusoutHandler(e){let o=e.relatedTarget;return this.open&&!this.contains(o)&&this.listbox.togglePopover(),!0}formResetCallback(){this.enabledOptions.forEach((e,o)=>{if(this.multiple){e.selected=!!e.defaultSelected;return}if(!e.defaultSelected){e.selected=!1;return}this.selectOption(o)}),this.setValidity()}getEnabledIndexInBounds(e,o=this.enabledOptions.length||0){return o===0?-1:(e+o)%o}inputHandler(e){this.open||this.listbox.showPopover(),this.updateFreeformOption();let o=this.control.value,r=this.enabledOptions.indexOf(this.filterOptions(o)[0]??null);return this.activeIndex=r,!0}insertControl(){if(!this._insertingControl){if(this._insertingControl=!0,this.controlSlot?.assignedNodes().forEach(e=>this.removeChild(e)),this.type===xr.combobox){Tl.render(this,this);return}Il.render(this,this),this._insertingControl=!1}}handleSearchCharacter(e){let o=this.searchString===e.repeat(this.searchString.length);this.searchString+=e;let r=this.searchString.length>1?this.filterOptions(this.searchString):[],n=!1;if(!r.length&&o&&(r=this.filterOptions(e),n=!0),r.length){let i=this.enabledOptions[this.activeIndex],a=r.indexOf(i),s=n?r[this.getEnabledIndexInBounds(a+1,r.length)]:a>=0?i:r[0];this.activeIndex=this.enabledOptions.indexOf(s)}clearTimeout(this.searchTimeout),this.searchTimeout=setTimeout(()=>{this.searchString="",this.searchTimeout=void 0},this.searchTimeoutMs)}keydownHandler(e){let o=0;switch(e.key){case"ArrowUp":{e.preventDefault(),o=-1;break}case"ArrowDown":{e.preventDefault(),o=1;break}case" ":case"Enter":case"Tab":{if(e.key===" "){if(this.isCombobox)break;e.preventDefault()}if(this.open){if(this.selectOption(this.activeIndex,!0),this.multiple)break;return this.listbox.hidePopover(),e.key==="Tab"}this.listbox.showPopover();break}case"Escape":{this.activeIndex=this.multiple?0:this.selectedIndex,this.listbox.hidePopover();break}}if(!o)return!this.isCombobox&&e.key.length===1&&e.key!==" "&&!e.ctrlKey&&!e.metaKey&&!e.altKey&&(this.open||this.listbox.showPopover(),this.handleSearchCharacter(e.key)),!0;if(!this.open){this.listbox.showPopover();return}let r=this.activeIndex;r+=o;let n=this.getEnabledIndexInBounds(r);return n===0&&this.freeformOption?.hidden&&(n=this.getEnabledIndexInBounds(r+o)),this.activeIndex=n,!0}mousedownHandler(e){if(!(this.disabled||e.target===this.control&&!this.isCombobox))return!Ge(e.target)}reportValidity(){return this.elementInternals.reportValidity()}selectOption(e=this.selectedIndex,o=!1){this.listbox.selectOption(e),this.control&&(this.control.value=this.displayValue),this.setValidity(),this.updateFreeformOption(),o&&this.$emit("change")}setValidity(e,o,r){if(!this.elementInternals)return;if(this.disabled||!this.required){this.elementInternals.setValidity({});return}let n=this.required&&this.listbox.selectedOptions.length===0;this.elementInternals.setValidity({valueMissing:n,...e},o??this.validationMessage,r??this.control)}slotchangeHandler(e){let o=e.target;bt(this,()=>{let r=o.assignedElements().find(n=>wn(n));r&&(this.listbox=r)})}updateFreeformOption(e=this.control.value){if(this.freeformOption){if(e===""||this.filterOptions(e,this.enabledOptions.filter(o=>!o.freeform)).length){this.freeformOption.value="",this.freeformOption.selected=!1,this.freeformOption.hidden=!0;return}this.freeformOption.value=e,this.freeformOption.hidden=!1}}connectedCallback(){super.connectedCallback(),E.enqueue(()=>{this.insertControl()}),Rt(this)}disconnectedCallback(){t.AnchorPositionFallbackObserver?.disconnect(),this.debounceController?.abort(),this.searchTimeout&&(clearTimeout(this.searchTimeout),this.searchTimeout=void 0,this.searchString=""),super.disconnectedCallback()}anchorPositionFallback(e){if(t.AnchorPositionFallbackObserver||(t.AnchorPositionFallbackObserver=new IntersectionObserver(o=>{o.forEach(({boundingClientRect:r,isIntersecting:n,target:i})=>{if(wn(i)){if(r.bottom>window.innerHeight){V(i.elementInternals,"flip-block",!0);return}r.top<0&&V(i.elementInternals,"flip-block",!1)}})},{threshold:1})),e){this.debounceController=new AbortController,t.AnchorPositionFallbackObserver.observe(this.listbox),window.addEventListener("scroll",this.repositionListbox,{passive:!0,capture:!0,signal:this.debounceController.signal}),window.addEventListener("resize",this.repositionListbox,{passive:!0,signal:this.debounceController.signal}),this.repositionListbox();return}t.AnchorPositionFallbackObserver.unobserve(this.listbox),this.debounceController?.abort(),this.frameId&&(cancelAnimationFrame(this.frameId),this.frameId=void 0)}};u([fe],D.prototype,"activeDescendant",null);u([P],D.prototype,"activeIndex",void 0);u([g({attribute:"aria-labelledby",mode:"fromView"})],D.prototype,"ariaLabelledBy",void 0);u([P],D.prototype,"control",void 0);u([g({mode:"boolean"})],D.prototype,"disabled",void 0);u([fe],D.prototype,"displayValue",null);u([g({attribute:"id"})],D.prototype,"id",void 0);u([P],D.prototype,"indicator",void 0);u([P],D.prototype,"indicatorSlot",void 0);u([g({attribute:"value",mode:"fromView"})],D.prototype,"initialValue",void 0);u([P],D.prototype,"listbox",void 0);u([g({mode:"boolean"})],D.prototype,"multiple",void 0);u([g],D.prototype,"name",void 0);u([P],D.prototype,"open",void 0);u([g],D.prototype,"placeholder",void 0);u([g({mode:"boolean"})],D.prototype,"required",void 0);u([g],D.prototype,"type",void 0);var kr=class extends D{};kr.define(zl);var Ll=v`
  ${I("inline-flex")}

  :host {
    background-color: ${R};
    border-radius: ${j};
    border: ${O} solid ${q};
    box-shadow: ${ir};
    box-sizing: border-box;
    flex-direction: column;
    margin: 0;
    min-inline-size: 160px;
    padding: ${Me};
    row-gap: ${Se};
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

    :host([popover]${Fl}) {
      margin-block-start: revert;
      translate: 0 -100%;
    }
  }
`;function qd(){return w`
    <template
      @beforetoggle="${(t,e)=>t.beforetoggleHandler(e.event)}"
      @click="${(t,e)=>t.clickHandler(e.event)}"
    >
      <slot ${W("defaultSlot")} @slotchange="${(t,e)=>t.slotchangeHandler(e.event)}"></slot>
    </template>
  `}var _l=qd();var jl={name:El,registry:b.registry,styles:Ll,template:_l};var Ue=class extends N{defaultSlotChanged(){this.slotchangeHandler()}multipleChanged(e,o){this.elementInternals.ariaMultiSelectable=o?"true":"false",V(this.elementInternals,"multiple",o),E.enqueue(()=>{this.options.forEach(r=>{r.multiple=!!o})})}optionsChanged(e,o){o?.forEach((r,n)=>{r.elementInternals.ariaPosInSet=`${n+1}`,r.elementInternals.ariaSetSize=`${o.length}`})}beforetoggleHandler(e){if(!this.dropdown)return!0;if(this.dropdown.disabled){this.dropdown.open=!1;return}return this.dropdown.open=e.newState==="open",!0}get enabledOptions(){return this.options?.filter(e=>!e.disabled)??Array.from(this.querySelectorAll("*")).filter(e=>Ge(e)&&!e.disabled)??[]}get selectedOptions(){return this.options?.filter(e=>e.selected)??[]}clickHandler(e){if(this.dropdown)return!0;let o=e.target;return Ge(o)&&this.selectOption(this.enabledOptions.indexOf(o)),!0}constructor(){super(),this.elementInternals=this.attachInternals(),this.elementInternals.role="listbox"}connectedCallback(){super.connectedCallback(),bt(this,()=>{this.id=this.id||Be("listbox-")},{shallow:!0})}handleChange(e,o){if(o==="multiple"){this.multiple=e.multiple;return}}selectOption(e=this.selectedIndex){let o=this.selectedIndex;if(!this.multiple)this.enabledOptions.forEach((r,n)=>{let i=n===e;r.selected=i,i&&(o=n)});else{let r=this.enabledOptions[e];r&&(r.selected=!r.selected),o=e}this.selectedIndex=o}slotchangeHandler(e){bt(this,()=>{if(this.defaultSlot){let o=this.defaultSlot.assignedElements().filter(r=>Ge(r));this.options=o}})}};u([P],Ue.prototype,"defaultSlot",void 0);u([P],Ue.prototype,"multiple",void 0);u([P],Ue.prototype,"options",void 0);u([P],Ue.prototype,"selectedIndex",void 0);u([P],Ue.prototype,"dropdown",void 0);Ue.define(jl);var Vl=`${b.prefix}-message-bar`;var Wl=v`
  :host {
    display: grid;
    box-sizing: border-box;
    font-family: ${$};
    font-size: ${K};
    line-height: ${ae};
    width: 100%;
    background: ${_o};
    color: ${_};
    border: 1px solid ${et};
    padding-inline: ${ue};
    border-radius: ${j};
    min-height: 36px;
    align-items: center;
    grid-template: 'icon body actions dismiss' / auto 1fr auto auto;
    contain: layout style paint;
  }

  :host([shape='square']) {
    border-radius: 0;
  }

  :host([intent='success']) {
    background-color: ${Yo};
    border-color: ${ia};
  }

  :host([intent='warning']) {
    background-color: ${Jo};
    border-color: ${Qo};
  }

  :host([intent='error']) {
    background-color: ${qo};
    border-color: ${Ko};
  }

  :host([layout='multiline']) {
    grid-template-areas:
      'icon body dismiss'
      'actions actions actions';
    grid-template-columns: auto 1fr auto;
    grid-template-rows: auto auto 1fr;
    padding-block: ${Et};
    padding-inline: ${ue};
  }

  .content {
    grid-area: body;
    padding-block: ${Et};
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
    color: ${_};
    margin-inline-end: ${tt};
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
    margin-inline-end: ${tt};
    gap: ${tt};
  }

  :host([layout='multiline']) .actions {
    margin-block-start: ${Et};
    margin-inline-end: 0;
  }

  :host([layout='multiline']) ::slotted([slot='dismiss']) {
    align-items: start;
    height: 100%;
  }

  ::slotted(*) {
    font-size: inherit;
  }
`;function Kd(){return w`
    <slot name="icon"></slot>
    <div class="content">
      <slot></slot>
    </div>
    <div class="actions">
      <slot name="actions"></slot>
    </div>
    <slot name="dismiss"></slot>
  `}var Gl=Kd();var Ul={name:Vl,registry:b.registry,styles:Wl,template:Gl};var Sr=class extends N{constructor(){super(),this.elementInternals=this.attachInternals(),this.dismissMessageBar=()=>{this.$emit("dismiss",{})},this.elementInternals.role="status"}};Sr.define(Ul);var Xl=v`
  ${I("inline-grid")}

  :host {
    -webkit-tap-highlight-color: transparent;
    ${mr}
    align-items: center;
    background-color: ${R};
    border-radius: ${j};
    box-sizing: border-box;
    color: ${ke};
    column-gap: ${Me};
    cursor: pointer;
    grid-template-areas: 'indicator start content';
    grid-template-columns: auto auto 1fr;
    min-height: 32px;
    padding: ${me};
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
    background-color: ${Mo};
    color: ${Eo};
  }

  :host(:active) {
    background-color: ${Lo};
    color: ${Do};
  }

  :host(${le}) {
    background-color: ${R};
    color: ${G};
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

  :host(${yr}) :is(slot[name='checked-indicator'] > *, ::slotted([slot='checked-indicator'])) {
    visibility: visible;
  }

  :host(${mt}) .checkmark-16-filled,
  :host(:not(${mt})) .checkmark-12-regular {
    display: none;
  }

  :host(${mt}) .checkmark-12-regular {
    background-color: ${R};
    border-radius: ${ge};
    border: ${O} solid ${Ct};
    box-sizing: border-box;
    cursor: pointer;
    fill: transparent;
    position: relative;
    visibility: visible;
    width: 16px;
  }

  :host(${mt}${yr}) .checkmark-12-regular {
    background-color: ${Ui};
    border-color: ${Ae};
    fill: ${Ro};
  }

  :host(${le}${mt}) .checkmark-12-regular {
    border-color: ${It};
  }

  :host(${le}${mt}${yr}) .checkmark-12-regular {
    background-color: ${At};
  }

  :host([active]) {
    border: ${ee} solid ${He};
  }

  @supports (selector(:host(:has(*)))) {
    :host(:has([slot='start']:not([size='16']))) {
      column-gap: ${me};
    }
  }

  :host(${Pl}) {
    column-gap: ${me};
    grid-template-areas:
      'indicator start content'
      'indicator start description';
  }

  ::slotted([slot='description']) {
    color: ${_};
    grid-area: description;
    ${br}
  }

  @media (forced-colors: active) {
    :host(${le}) {
      color: GrayText;
    }
  }
`;var Yd=w.partial(`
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
`);function Jd(t={}){return w`
    <slot name="checked-indicator">${je(t.checkedIndicator)}</slot>
    ${Oe(t)}
    <div class="content" part="content">
      <slot ${Ne({property:"freeformOutputs",filter:Zr("output")})}></slot>
    </div>
    <div class="description" part="description">
      <slot name="description" ${Ne("descriptionSlot")}></slot>
    </div>
  `}var ql=Jd({checkedIndicator:Yd});var Kl={name:Dl,registry:b.registry,styles:Xl,template:ql};var U=class extends N{currentSelectedChanged(e,o){this.selected=!!o}defaultSelectedChanged(e,o){this.selected=!!o}descriptionSlotChanged(e,o){V(this.elementInternals,"description",!!o?.length)}disabledChanged(e,o){this.elementInternals.ariaDisabled=this.disabled?"true":"false",V(this.elementInternals,"disabled",this.disabled),this.setFormValue(!this.disabled&&this.selected?this.value:null)}disabledAttributeChanged(e,o){this.disabled=!!o}initialValueChanged(e,o){this._value=o}multipleChanged(e,o){V(this.elementInternals,"multiple",o),this.selected=!1}get form(){return this.elementInternals.form}static{this.formAssociated=!0}get labels(){return Object.freeze(Array.from(this.elementInternals.labels))}get selected(){return S.track(this,"selected"),!!this.currentSelected}set selected(e){this.currentSelected=e,E.enqueue(()=>{this.elementInternals&&(this.setFormValue(e?this.value:null),this.elementInternals.ariaSelected=e?"true":"false",V(this.elementInternals,"selected",e))}),S.notify(this,"selected")}get text(){return this.freeform?this.value.replace(/\s+/g," ").trim():(this.textAttribute??this.textContent)?.replace(/\s+/g," ").trim()??""}get value(){return S.track(this,"value"),this._value??this.text}set value(e){this._value=e,this.$fastController.isConnected&&(this.setFormValue(this.selected?e:null),this.freeformOutputs?.forEach(o=>{o.value=e}),S.notify(this,"value"))}connectedCallback(){super.connectedCallback(),this.freeform&&(this.value="",this.hidden=!0,this.selected=!1)}constructor(){super(),this.id=Be("option-"),this.initialValue="",this.multiple=!1,this.elementInternals=this.attachInternals(),this._value=this.initialValue,this.elementInternals.role="option"}setFormValue(e,o){if(this.disabled){this.elementInternals.setFormValue(null);return}this.elementInternals.setFormValue(e,e??o)}toggleSelected(e=!this.selected){this.selected=e}};u([g({attribute:"current-selected",mode:"boolean"})],U.prototype,"currentSelected",void 0);u([g({attribute:"selected",mode:"boolean"})],U.prototype,"defaultSelected",void 0);u([P],U.prototype,"descriptionSlot",void 0);u([P],U.prototype,"disabled",void 0);u([g({attribute:"disabled",mode:"boolean"})],U.prototype,"disabledAttribute",void 0);u([g({attribute:"form"})],U.prototype,"formAttribute",void 0);u([g({mode:"boolean"})],U.prototype,"freeform",void 0);u([g({attribute:"id"})],U.prototype,"id",void 0);u([g({attribute:"value",mode:"fromView"})],U.prototype,"initialValue",void 0);u([P],U.prototype,"multiple",void 0);u([g],U.prototype,"name",void 0);u([P],U.prototype,"start",void 0);u([g({attribute:"text",mode:"fromView"})],U.prototype,"textAttribute",void 0);U.define(Kl);var Yl=`${b.prefix}-spinner`;var Jl=v`
  ${I("inline-flex")}

  :host {
    --duration: 1.5s;
    --indicatorSize: ${te};
    --size: 32px;
    height: var(--size);
    width: var(--size);
    contain: strict;
    content-visibility: auto;
  }

  :host([size='tiny']) {
    --indicatorSize: ${ee};
    --size: 20px;
  }
  :host([size='extra-small']) {
    --indicatorSize: ${ee};
    --size: 24px;
  }
  :host([size='small']) {
    --indicatorSize: ${ee};
    --size: 28px;
  }
  :host([size='large']) {
    --indicatorSize: ${te};
    --size: 36px;
  }
  :host([size='extra-large']) {
    --indicatorSize: ${te};
    --size: 40px;
  }
  :host([size='huge']) {
    --indicatorSize: ${io};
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
    animation: none var(--duration) infinite ${Dt};
  }

  .progress {
    animation-timing-function: linear;
    animation-name: spin-linear;
  }

  .background {
    border: var(--indicatorSize) solid ${Uo};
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
    color: ${Go};
    box-sizing: border-box;
    border-radius: 50%;
    border: var(--indicatorSize) solid transparent;
    border-block-start-color: currentcolor;
    border-right-color: currentcolor;
  }

  :host([appearance='inverted']) .indicator {
    color: ${Zi};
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
`;var Ql=w`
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
`;var Zl={name:Yl,registry:b.registry,styles:Jl,template:Ql};var Br=class extends N{constructor(){super(),this.elementInternals=this.attachInternals(),this.elementInternals.role="progressbar"}};var wr=class extends Br{};wr.define(Zl);function _t(t,e="-tab"){return t?.nodeType!==Node.ELEMENT_NODE?!1:t.tagName.toLowerCase().endsWith(e)}var ec=`${b.prefix}-tab`;var tc=v`
  ${I("inline-flex")}

  :host {
    position: relative;
    flex-direction: row;
    align-items: center;
    cursor: pointer;
    box-sizing: border-box;
    justify-content: center;
    line-height: ${Z};
    font-family: ${$};
    font-size: ${ie};
    color: ${ke};
    fill: currentcolor;
    grid-row: 1;
    padding: ${ue} ${Le};
    border-radius: ${j};
    gap: 4px;
  }

  :host .tab-content {
    display: inline-flex;
    flex-direction: column;
    padding: 0 2px;
    grid-column: 3;
  }

  :host([aria-selected='true']) {
    color: ${X};
    font-weight: ${H};
  }

  /* adds hidden textContent to prevent shifting ui on bold / unbolding of text */
  :host .tab-content::after {
    content: var(--textContent);
    visibility: hidden;
    height: 0;
    line-height: ${Z};
    font-weight: ${H};
  }

  :host([aria-selected='true'])::after {
    background-color: ${Ae};
    border-radius: ${ce};
    content: '';
    inset: 0;
    position: absolute;
    z-index: 2;
  }

  :host([aria-selected='false']:hover)::after {
    background-color: ${dt};
    border-radius: ${ce};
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
      background-color: ${dt};
    }
  }

  :host([aria-selected='true'][disabled])::after {
    background-color: ${G};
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
    fill: ${G};
    color: ${G};
    pointer-events: none;
  }

  :host([disabled]:hover)::after {
    background-color: unset;
  }

  :host(:focus) {
    outline: none;
  }

  :host(:focus-visible) {
    border-radius: ${ge};
    box-shadow: 0 0 0 3px ${He};
    outline: 1px solid ${Xo};
  }

  @media (forced-colors: active) {
    :host([aria-selected='true'])::after {
      background-color: Highlight;
    }
  }
`;function Qd(t={}){return w`
    <template>
      ${Oe(t)}
      <span class="tab-content"><slot></slot></span>
      ${rt(t)}
    </template>
  `}var oc=Qd({});var rc={name:ec,registry:b.registry,styles:tc,template:oc};var jt=class extends N{disabledChanged(e,o){this.setDisabledSideEffect(o)}constructor(){super(),this.elementInternals=this.attachInternals(),this.elementInternals.role="tab"}connectedCallback(){super.connectedCallback(),this.slot||="tab",this.role??="tab",this.setDisabledSideEffect(this.disabled),this.styles&&this.$fastController.removeStyles(this.styles),this.styles=v`
      :host {
        --textContent: '${this.textContent}';
      }
    `,this.$fastController.addStyles(this.styles),Rt(this)}setDisabledSideEffect(e){e?this.setAttribute("aria-disabled","true"):this.removeAttribute("aria-disabled"),this.tabIndex=e&&this.getAttribute("aria-selected")!=="true"?-1:0}};u([g({mode:"boolean"})],jt.prototype,"disabled",void 0);nt(jt,Ie);jt.define(rc);var po=hr,nc=`${b.prefix}-tablist`;var ic=v`
  ${I("flex")}

  :host {
    --tabPaddingInline: ${Le};
    --tabPaddingBlock: ${ue};
    --tabIndicatorInsetInline: var(--tabPaddingInline);
    --tabIndicatorInsetBlock: 0;
    box-sizing: border-box;
    color: ${ke};
    flex-direction: row;
    position: relative;
  }

  :host([size='small']) {
    --tabPaddingBlock: ${zt};
    --tabPaddingInline: ${me};
  }

  :host([size='large']) {
    --tabPaddingBlock: ${Hs};
    --tabPaddingInline: ${Le};
  }

  :host([orientation='vertical']) {
    --tabPaddingBlock: ${pt};
    --tabIndicatorInsetBlock: ${pt};
    --_col-start-width: 0px;
    display: grid;
    grid-template-columns: ${Le} var(--_col-start-width) 1fr auto ${Le};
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
    --tabPaddingBlock: ${Rs};
    --tabIndicatorInsetBlock: ${zt};
  }

  :host([orientation='vertical'][size='large']) {
    --tabPaddingBlock: ${pt};
    --tabIndicatorInsetBlock: ${Et};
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
    height: ${te};
    margin-block-start: auto;
  }

  :host([orientation='vertical']) ::slotted([slot='tab'])::after {
    width: ${te};
    height: unset;
    margin-block-start: unset;
  }

  /* ::before adds a secondary indicator placeholder that appears right after click on the active tab */
  :host ::slotted([slot='tab'])::before {
    height: ${te};
    border-radius: ${ce};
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
    background-color: ${G};
  }

  :host ::slotted([slot='tab'][aria-selected='false']:hover)::after {
    height: ${te};
    margin-block-start: auto;
    transform-origin: left;
  }

  :host([orientation='vertical']) ::slotted([slot='tab'])::before,
  :host([orientation='vertical']) ::slotted([slot='tab'][aria-selected='false']:hover)::after {
    height: unset;
    width: ${te};
    margin-inline-end: auto;
    transform-origin: top;
  }

  :host([size='small']) ::slotted([slot='tab']) {
    font-size: ${ie};
    line-height: ${Z};
  }

  :host([size='large']) ::slotted([slot='tab']) {
    font-size: ${Ce};
    line-height: ${Te};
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
    color: ${G};
  }

  :host([disabled]) ::slotted([slot='tab']) {
    pointer-events: none;
    cursor: not-allowed;
    color: ${G};
  }

  :host([disabled]) ::slotted([slot='tab']:after) {
    background-color: ${G};
  }

  :host([disabled]) ::slotted([slot='tab'][aria-selected='true'])::after {
    background-color: ${G};
  }

  :host([disabled]) ::slotted([slot='tab']:hover):before {
    content: unset;
  }

  :host([appearance='subtle']) ::slotted([slot='tab']:hover) {
    background-color: ${jo};
    color: ${zo};
    fill: ${Ri};
  }

  :host([appearance='subtle']) ::slotted([slot='tab']:active) {
    background-color: ${ro};
    fill: ${ro};
    color: ${X};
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
      background-color: ${Ae};
      content: '';
      inline-size: 100%;
      inset-block: auto anchor(end);
      inset-inline: anchor(center) auto;
      position: fixed;
      position-anchor: --tab;
      transform: translateX(-50%);
      transition-property: inset-inline, width;
      transition-duration: ${_s};
      transition-timing-function: ${ar};
      z-index: 3;

      /* These styles should be in sync with tab.styles.ts’s :host::after */
      border-radius: ${ce};
      width: calc(anchor-size() - var(--tabIndicatorInsetInline) * 2);
      height: ${te};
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
      width: ${te};
      height: calc(anchor-size() - var(--tabIndicatorInsetBlock) * 2);
    }

    :host([disabled])::after {
      background-color: ${G};
    }
  }
`;var ac=w`
  <template
    @click="${(t,e)=>t.handleClick(e.event)}"
    @focusin="${(t,e)=>t.handleFocusIn(e.event)}"
  >
    <slot name="tab" ${Ne("slottedTabs")}></slot>
  </template>
`;var sc={name:nc,registry:b.registry,styles:ic,template:ac};var Vt={INFERRED_ROLE:"data-fg-ir",ITEM:"data-fg-item",AUTHOR_TABINDEX:"data-fg-ati",SEGMENT:"data-fg-seg",SEGMENT_START:"data-fg-segs"},Xe={TOOLBAR:"toolbar",TABLIST:"tablist",RADIOGROUP:"radiogroup",LISTBOX:"listbox",MENU:"menu",MENUBAR:"menubar",NONE:"none"},pk=[Xe.TOOLBAR,Xe.TABLIST,Xe.RADIOGROUP,Xe.LISTBOX,Xe.MENU,Xe.MENUBAR,Xe.NONE];function $r(t,e){return t.contains(e)}function lc(){return"focusgroup"in(globalThis?.HTMLElement?.prototype??{})||"focusGroup"in(globalThis?.HTMLElement?.prototype??{})}function cc(t,e,o){let r="forward",n="backward",i="block",a="inline";if(Zd(t.composedPath()[0]))return t.key==="Tab"?t.shiftKey?n:r:null;if(t.shiftKey||t.ctrlKey||t.metaKey)return null;let{writingMode:s,direction:l}=window.getComputedStyle(e),d=!s.startsWith("horizontal-"),c=l==="rtl",f=d?i:a,x=d?a:i,h=d?s.endsWith("-rl")!==c:c,m=d&&c,y={ArrowUp:{axis:x,dir:m?r:n},ArrowDown:{axis:x,dir:m?n:r},ArrowLeft:{axis:f,dir:h?r:n},ArrowRight:{axis:f,dir:h?n:r},Home:{dir:"start"},End:{dir:"end"}}[t.key];return!y||o&&y.axis&&y.axis!==o?null:y.dir}function Zd(t){return t?.nodeType===Node.ELEMENT_NODE&&(["INPUT","TEXTAREA","SELECT"].includes(t.nodeName)&&!["checkbox","radio"].includes(t.getAttribute("type"))||t.isContentEditable||["AUDIO","VIDEO"].includes(t.nodeName)&&t.hasAttribute("controls")||["IFRAME","OBJECT"].includes(t.nodeName))}globalThis.__FOCUSGROUP_POLYFILL__??={o:new Set,b:!1};var dc=globalThis.__FOCUSGROUP_POLYFILL__;var eu=dc.o;function Pr(){for(let t of eu)t.takeRecords()}var Pn=class{#t;#e;#n=null;#p=void 0;#c=!1;#s=!0;#r;#o=null;#i=!1;#l=null;#h=new AbortController;#d;#u;constructor(t,e,o={}){if(lc()||!t)return;this.#t=t,this.#e=e,this.#d=o.decorateOwner,this.#u=o.decorateItem,this.#f(o.definition),this.#d?.(this.#t,this.#n),this.#g();let r={signal:this.#h.signal};this.#t.addEventListener("keydown",this.#x.bind(this),r),this.#t.addEventListener("focusin",this.#y.bind(this),r),this.#t.addEventListener("focusout",this.#k.bind(this),r)}disconnect(){this.#a(),this.#h.abort(),this.#e?.disconnect?.(),this.#t=null}update(t={}){if(this.#t){if(t.definition!==void 0&&(this.#f(t.definition),this.#d?.(this.#t,this.#n)),t.authorTabindexChanges)for(let e of t.authorTabindexChanges)e.setAttribute(Vt.AUTHOR_TABINDEX,e.getAttribute("tabindex")??"none");this.#m(),this.#g()}}#f(t){this.#n=t?.behavior??null,this.#c=t?.wrap??!1,this.#p=t?.axis,this.#s=t?.memory??!0,this.#s||(this.#o=null)}#g(){if(!this.#n||this.#n===Xe.NONE){this.#m();return}this.#e.decorate?.();for(let{element:e,segmentBoundary:o}of this.#e.items())this.#u?.(e,this.#n),e.setAttribute(Vt.AUTHOR_TABINDEX,e.getAttribute("tabindex")??"none"),e.tabIndex=o?0:-1;(!this.#o?.isConnected||!(this.#e.isItem?.(this.#o)??this.#e.contains(this.#o)))&&(this.#o=null);let t=this.#o??this.#e.start??this.#e.first?.()??null;t&&(t.tabIndex=0,this.#r=t,this.#a(),this.#b(t)),this.#e.flush?.()}#m(){this.#a();let t=!1;for(let{element:e}of this.#e.items()){t=!0,this.#u?.(e,null);let o=e.getAttribute(Vt.AUTHOR_TABINDEX);o&&(o==="none"?e.removeAttribute("tabindex"):e.setAttribute("tabindex",o),e.removeAttribute(Vt.AUTHOR_TABINDEX))}this.#e.undecorate?.(),t&&this.#e.flush?.()}#x(t){let e=t.composedPath()[0];if(t.defaultPrevented||e===this.#t||!this.#e.contains(e))return;let o;switch(cc(t,e,this.#p)){case"start":o=this.#e.first();break;case"end":o=this.#e.last();break;case"forward":o=this.#e.next(e),!o&&this.#c&&(o=this.#e.first());break;case"backward":o=this.#e.previous(e),!o&&this.#c&&(o=this.#e.last());break}o&&o!==e&&(this.#v(e,o,!0),this.#o=o,t.preventDefault())}#y(t){let e=t.composedPath()[0];if(e===this.#t&&this.#i&&(!t.relatedTarget||!$r(this.#t,t.relatedTarget))){let r=this.#o||this.#r;this.#a(),r&&r.focus(),t.stopPropagation();return}if(!this.#e.contains(e))return;this.#i&&this.#a();let o=this.#o;if(this.#o=e,o!==e&&e.tabIndex<0){let r=o??this.#r;r&&this.#v(r,e)}}#k(t){if(!t.relatedTarget||!$r(this.#t,t.relatedTarget)){let r=this.#s?this.#o||this.#r:this.#r;r&&this.#b(r)}if(t.relatedTarget&&$r(this.#t,t.relatedTarget)||this.#s||!this.#r)return;let e=this.#o;this.#o=null;let o=this.#e.start??this.#e.first?.()??null;if(e!==this.#r||o!==this.#r){for(let{element:r,segmentBoundary:n}of this.#e.items())r.tabIndex=n?0:-1;o&&(o.tabIndex=0,this.#r=o),this.#e.flush?.()}}#b(t){let e=(t.assignedSlot??t).getRootNode(),o=e instanceof ShadowRoot&&e.host.hasAttribute(Vt.AUTHOR_TABINDEX);this.#i||!o||(this.#l=this.#t.getAttribute("tabindex"),this.#t.tabIndex=0,this.#i=!0,Pr())}#a(){this.#i&&(this.#l!==null?this.#t.setAttribute("tabindex",this.#l):this.#t.removeAttribute("tabindex"),this.#i=!1,this.#l=null,this.#e.flush?.(),Pr())}#v(t,e,o=!1){e.tabIndex=0,o&&e.focus(),t.tabIndex=this.#e.sameSegment?.(t,e)??!0?-1:0,this.#a(),Pr()}};var Fr=class{constructor(e,o){this.getItems=e,this.getStart=o}get start(){return this.getStart?.()??null}first(){return this.getItems()[0]??null}last(){let e=this.getItems();return e[e.length-1]??null}next(e){let o=this.getItems(),r=o.indexOf(e);return r===-1?null:o[r+1]??null}previous(e){let o=this.getItems(),r=o.indexOf(e);return r<=0?null:o[r-1]??null}*items(){for(let e of this.getItems())yield{element:e}}contains(e){return this.getItems().includes(e)}};var qe=class extends N{disabledChanged(e,o){this.elementInternals&&V(this.elementInternals,"disabled",o),this.setTabs({forceDisabled:!0})}orientationChanged(e,o){this.elementInternals&&(this.elementInternals.ariaOrientation=o??po.horizontal,fr(this.elementInternals,e,o,po)),this.setTabs()}activeidChanged(e,o){this.tabs?.length>0&&this.changeTab(e,o)}slottedTabsChanged(e,o){this.tabs=o?.filter(r=>_t(r))??[]}tabsChanged(e,o){this.tabs?.length>0&&this.setTabs({connectToPanel:!0})}setTabs({connectToPanel:e=!1,forceDisabled:o=!1}={}){if(!this.tabs)return;let r=this.getRootNode(),n="";for(let i of this.tabs){if(i.slot!=="tab")continue;i.id||=Be("tab-"),o?i.disabled=this.disabled:i.disabled=i.disabled||this.disabled,!n&&!i.disabled&&(n=i.id);let a=this.activeid===i.id;if(i.toggleAttribute("focusgroupstart",a),i.setAttribute("aria-selected",a.toString()),e){let s=i.getAttribute("aria-controls")??"",l=r.getElementById(s);s&&l&&(l.role??="tabpanel",l.hidden=this.activeid!==i.id,this.tabPanelMap.set(i,l))}}this.disabled||(this.activeid?this.changeTab(void 0,this.activeid):n&&(this.activeid=n))}handleFocusIn(e){let o=e.target;!_t(o)||o.disabled||(this.activeid=o.id)}handleClick(e){if(e.isTrusted)return;let o=e.target;!_t(o)||o.disabled||(this.activeid=o.id)}changeTab(e,o){let r=this.getRootNode(),n=e?r.getElementById(e):null,i=r.getElementById(o);if(!_t(i)||i.disabled||!this.contains(i))return;if(n){n.setAttribute("aria-selected","false"),_t(n)&&n.disabled&&(n.tabIndex=-1);let s=this.tabPanelMap.get(n);s&&(s.hidden=!0)}i.setAttribute("aria-selected","true");let a=this.tabPanelMap.get(i);a&&(a.hidden=!1),this.activetab=i,this.change()}constructor(){super(),this.elementInternals=this.attachInternals(),this.disabled=!1,this.orientation=po.horizontal,this.tabs=[],this.tabPanelMap=new WeakMap,this.change=()=>{this.$emit("change",this.activetab)},this.elementInternals.role="tablist",this.elementInternals.ariaOrientation=this.orientation??po.horizontal}connectedCallback(){super.connectedCallback(),this.role??="tablist",this.hasAttribute("focusgroup")||this.setAttribute("focusgroup","tablist inline block"),bt(this,()=>{this.setTabs()},{shallow:!0})}};u([g({mode:"boolean"})],qe.prototype,"disabled",void 0);u([g],qe.prototype,"orientation",void 0);u([g],qe.prototype,"activeid",void 0);u([P],qe.prototype,"slottedTabs",void 0);u([P],qe.prototype,"tabs",void 0);var Nr=class extends qe{disconnectedCallback(){this.fg?.disconnect(),super.disconnectedCallback()}tabsChanged(e,o){super.tabsChanged(e,o),this.fgItems??=new Fr(()=>this.tabs?.filter(r=>(r.getAttribute("aria-selected")==="true"||!r.disabled)&&!r.hidden)??[],()=>this.activetab??null),this.fg?this.fg.update():this.fg=new Pn(this,this.fgItems,{definition:{behavior:"tablist",axis:void 0,memory:!1,wrap:!0}})}};Nr.define(sc);var uc="A module may call only the portal's /api/ paths.";function pc(t,e){if(typeof t!="string"||!t.startsWith("/api/")||t.includes("\\"))throw new Error(uc);let o=new URL(e),r=new URL("./api/",o),n=new URL(`.${t}`,o);if(n.origin!==o.origin||!n.pathname.startsWith(r.pathname))throw new Error(uc);return n}var tu=/^[a-z][a-z0-9-]*$/,ou=/^[a-z][a-z0-9-]*$/,ru=/^[A-Za-z0-9][A-Za-z0-9._-]*$/,vt=t=>t!==null&&typeof t=="object"&&!Array.isArray(t),pe=t=>typeof t=="string"?t.trim():"";function nu(t,e){let o=`./extensions/${t}/`;return typeof e!="string"||!e.startsWith(o)?!1:e.slice(o.length).split("/").every(n=>n!==".."&&n!=="."&&ru.test(n))}function iu(t){return typeof t=="string"&&(t.endsWith(".js")||t.endsWith(".mjs"))}function au(t){return t===void 0||t==="all"?"all":Array.isArray(t)&&t.length>0&&t.every(e=>pe(e))?t.map(e=>pe(e).toLowerCase()):null}function su(t){return(vt(t)&&Array.isArray(t.refused)?t.refused:[]).filter(o=>vt(o)&&typeof o.provider=="string"&&typeof o.problem=="string").map(o=>({provider:o.provider,problem:o.problem}))}function Fn(t){let e=[],o=[],r=[],n=[],i=[],a=vt(t)&&Array.isArray(t.extensions)?t.extensions:[],s=new Set;for(let l of a){let d=vt(l)?l.provider:void 0;if(typeof d!="string"||!tu.test(d)){e.push(`An extension has no valid provider name: ${JSON.stringify(d)}.`);continue}if(s.has(d)){e.push(`The provider ${d} is listed twice; the first listing applies.`);continue}s.add(d),o.push({provider:d,title:pe(l.title)||d,summary:pe(l.summary)});let c=new Set,f=(h,m,y)=>{let F=`${d} ${h} ${JSON.stringify(y)}`;return typeof y!="string"||!ou.test(y)?(e.push(`The ${F} needs an id of lowercase letters, digits, and hyphens.`),!1):nu(d,m.module)?iu(m.module)?c.has(`${h}/${y}`)?(e.push(`The ${F} is declared twice; the first declaration applies.`),!1):(c.add(`${h}/${y}`),!0):(e.push(`The ${F} names a module that is not a script ending in .js or .mjs: ${JSON.stringify(m.module)}.`),!1):(e.push(`The ${F} names a module outside its provider's folder: ${JSON.stringify(m.module)}.`),!1)};[l.headerAction,...Array.isArray(l.headerActions)?l.headerActions:[]].filter(h=>h!==void 0).forEach((h,m)=>{if(vt(h)){if(m>0||r.some(y=>y.provider===d)){e.push(`The provider ${d} declares more than one header action; only the first applies.`);return}if(!pe(h.label)){e.push(`The ${d} header action ${JSON.stringify(h.id)} needs a label.`);return}f("header action",h,h.id)&&r.push({provider:d,id:h.id,label:pe(h.label),module:h.module})}});for(let h of Array.isArray(l.blades)?l.blades:[]){if(!vt(h))continue;let m=au(h.appliesTo);if(m===null){e.push(`The ${d} blade ${JSON.stringify(h.id)} needs appliesTo "all" or a list of resource types.`);continue}if(!pe(h.title)){e.push(`The ${d} blade ${JSON.stringify(h.id)} needs a title.`);continue}f("blade",h,h.id)&&n.push({provider:d,id:h.id,title:pe(h.title),summary:pe(h.summary),appliesTo:m,module:h.module})}for(let h of Array.isArray(l.search)?l.search:[])if(vt(h)){if(!pe(h.scope)){e.push(`The ${d} search provider ${JSON.stringify(h.id)} needs a scope.`);continue}f("search provider",h,h.id)&&i.push({provider:d,id:h.id,scope:pe(h.scope),label:pe(h.label)||pe(h.scope),module:h.module})}}return{problems:e,refused:su(t),providers:o,headerActions:r,blades:n,searchProviders:i,bladesFor(l){let d=typeof l=="string"?l.toLowerCase():"",c=n.filter(x=>x.appliesTo==="all"),f=n.filter(x=>x.appliesTo!=="all"&&x.appliesTo.includes(d));return[...c,...f]}}}var hc="http://www.w3.org/2000/svg";function B(t,e,...o){let r=document.createElement(t);for(let[i,a]of Object.entries(e??{}))a==null||a===!1||(i==="dataset"?Object.assign(r.dataset,a):i.startsWith("on")&&typeof a=="function"?r.addEventListener(i.slice(2),a):r.setAttribute(i,a===!0?"":String(a)));let n=i=>{Array.isArray(i)?i.forEach(n):i!=null&&i!==!1&&r.append(i)};return o.forEach(n),r}var fc={mail:[["rect",{x:2.5,y:4.5,width:15,height:11,rx:2}],["path",{d:"M3.2 6.2 10 11l6.8-4.8"}]],search:[["circle",{cx:8.5,cy:8.5,r:5}],["path",{d:"M12.3 12.3 17 17"}]],dismiss:[["path",{d:"M5 5l10 10M15 5 5 15"}]],back:[["path",{d:"M11.5 4 5.5 10l6 6M6 10h9.5"}]],trash:[["path",{d:"M4 6h12M8 6V4h4v2M5.5 6l.7 10h7.6l.7-10M8.5 9v4.5M11.5 9v4.5"}]],resource:[["path",{d:"M10 2.5 16.5 6v8L10 17.5 3.5 14V6zM3.7 6.1 10 9.8l6.3-3.7M10 9.8v7.5"}]],person:[["circle",{cx:10,cy:6.5,r:3}],["path",{d:"M4 16.5c.5-3 3-4.5 6-4.5s5.5 1.5 6 4.5"}]],group:[["circle",{cx:7.5,cy:7,r:2.5}],["circle",{cx:13.5,cy:7.5,r:2}],["path",{d:"M2.5 15.5c.4-2.5 2.4-3.8 5-3.8s4.6 1.3 5 3.8M13 11.8c2.2-.2 4 .9 4.5 3.2"}]],key:[["circle",{cx:6.5,cy:10,r:3.5}],["path",{d:"M10 10h7.5M15 10v3M17.5 10v2"}]],secret:[["rect",{x:4,y:9,width:12,height:8,rx:1.5}],["path",{d:"M7 9V6.5a3 3 0 0 1 6 0V9"}]],certificate:[["rect",{x:3,y:3.5,width:14,height:10,rx:1.5}],["path",{d:"M6.5 7h7M6.5 10h4M12.5 13.5 12 17l1.5-1 1.5 1-.5-3.5"}]],vault:[["rect",{x:3,y:3.5,width:14,height:13,rx:2}],["circle",{cx:10,cy:10,r:2.5}],["path",{d:"M10 7.5V6M10 14v-1.5"}]],tag:[["path",{d:"M3.5 3.5H10l6.5 6.5-6.5 6.5L3.5 10zM7 7h.01"}]],warning:[["path",{d:"M10 3 17.5 16.5h-15zM10 8v4M10 14.3h.01"}]],dot:[["circle",{cx:10,cy:10,r:3}]]};function Ar(t,{size:e=20}={}){let o=document.createElementNS(hc,"svg");for(let[r,n]of Object.entries({viewBox:"0 0 20 20",width:e,height:e,"aria-hidden":"true",focusable:"false"}))o.setAttribute(r,String(n));for(let[r,n]of fc[t]??fc.dot){let i=document.createElementNS(hc,r);for(let[a,s]of Object.entries(n))i.setAttribute(a,String(s));o.append(i)}return B("span",{class:"ext-icon","aria-hidden":"true"},o)}function Cr(t,e,o,r={}){return B("fluent-button",{appearance:"subtle",...r,role:"button","icon-only":!0,"aria-label":e,title:e,onclick:o},Ar(t))}function gc(t,e,o={}){return B("fluent-button",{appearance:"secondary",...o,role:"button",onclick:e},t)}function mc(t){if(t==null||t==="")return"";let e=new Date(t);return Number.isNaN(e.getTime())?String(t):e.toLocaleString(void 0,{year:"numeric",month:"short",day:"numeric",hour:"numeric",minute:"2-digit"})}var lu=0,ho=t=>`${t}-${++lu}`;var bc="Each tab comes from a service installed in this Azure Double. Tabs that apply to every resource come first, and tabs that apply only to this type of resource follow.";function vc({registry:t,loadModule:e,contextFor:o,overlay:r,router:n}){let i=null,a=null,s=null,l=null,d=null,c=!1,f=null,x=0;function h(){x+=1;try{f?.()}catch(k){console.warn("A blade's dispose function failed.",k)}f=null}function m(){if(i)return;a=B("h2",{slot:"title",class:"ext-panel-title"}),s=B("p",{class:"ext-type"}),l=B("div",{class:"ext-panel"});let k=Cr("dismiss","Close",()=>i.hide(),{slot:"close"});i=B("fluent-drawer",{type:"modal",position:"end","data-surface":"resource"},B("fluent-drawer-body",{},a,k,s,l)),i.addEventListener("toggle",T=>{c=(T.detail?.newState??T.newState)==="open",!c&&(h(),d=null,n.clear("resource"))}),r(i)}async function y(k,T,M,we){h();let be=x;M.replaceChildren(B("p",{class:"ext-loading",role:"status"},B("fluent-spinner",{size:"tiny"}),` Loading ${T.title}\u2026`)),we.textContent=T.summary;try{let it=await e(T);if(typeof it.mount!="function")throw new Error("The module exports no mount function.");if(be!==x)return;let xt=B("div",{class:"ext-blade","data-blade-root":`${T.provider}/${T.id}`});M.replaceChildren(xt);let Ke=await it.mount(xt,o(T,{resource:k,close:()=>i.hide()}));if(be!==x){typeof Ke=="function"&&Ke();return}f=typeof Ke=="function"?Ke:null}catch(it){if(be!==x)return;console.warn(`The blade ${T.provider}/${T.id} could not load.`,it),M.replaceChildren(B("fluent-message-bar",{intent:"error",role:"alert"},`${T.title} could not load. Close the panel and open it again to retry.`))}}function F(k,T){let M=t.bladesFor(k.type);if(a.textContent=k.name,s.textContent=k.type||"Resource",i.setAttribute("aria-label",k.name),i.dialog?.setAttribute("aria-label",k.name),M.length===0){l.replaceChildren(B("p",{class:"ext-lede"},bc),B("div",{class:"ext-empty"},B("p",{class:"ext-empty-title"},"No installed service adds a view for this resource type"),B("p",{},"Install a service that manages this type of resource, and its tabs appear here.")));return}let we=M.find(he=>`${he.provider}/${he.id}`===T)??M[0],be=new Map(M.map(he=>[he,ho("ext-tab")])),it=ho("ext-tabpanel"),xt=B("p",{class:"ext-blade-summary"}),Ke=B("div",{class:"ext-blade-region"}),fo=B("fluent-tablist",{"aria-label":`Views of ${k.name}`,activeid:be.get(we)},M.map(he=>B("fluent-tab",{id:be.get(he),"aria-controls":it},he.title)));fo.addEventListener("change",()=>{let he=M.find(Sc=>be.get(Sc)===fo.activeid);he&&(Nn.setAttribute("aria-labelledby",fo.activeid),n.replace(`#resource?${new URLSearchParams({id:k.id,type:k.type,name:k.name,blade:`${he.provider}/${he.id}`})}`),y(k,he,Ke,xt))});let Nn=B("div",{role:"tabpanel",id:it,"aria-labelledby":be.get(we),class:"ext-tabpanel"},xt,Ke);l.replaceChildren(B("p",{class:"ext-lede"},bc),fo,Nn),y(k,we,Ke,xt)}return{open(k){let T=k.params.get("id");if(!T){i&&d&&i.hide(),n.clear("resource");return}let M=k.params.get("type")??"",we=k.params.get("name")||T.split("/").filter(Boolean).at(-1)||T,be={id:T,type:M,name:we};m(),h(),d=be,F(be,k.params.get("blade")),c||i.show()},close(){i&&d&&i.hide()}}}function cu(t){try{return decodeURIComponent(t)}catch{return t}}function xc(t){let e=t.startsWith("#")?t.slice(1):t;if(!e)return null;let o=e.indexOf("?"),r=o<0?e:e.slice(0,o),n=new URLSearchParams(o<0?"":e.slice(o+1)),[i,...a]=r.split("/").map(cu);return i?{route:i,parts:a,params:n}:null}function yc(t=window){let e=new Map,o=null,r=null,n=(a,s)=>{for(let l of[...e.get(a)??[]])try{l(s)}catch(d){console.warn(`A listener for the route ${a} failed.`,d)}},i=()=>{let a=xc(t.location.hash);if(r=null,a&&!e.get(a.route)?.size){r=a;return}let s=o;o=a,s&&(!o||o.route!==s.route)&&n(s.route,null),o&&n(o.route,o)};return{start(){t.addEventListener("hashchange",i),i()},listen(a,s){if(e.has(a)||e.set(a,new Set),e.get(a).add(s),r?.route===a)i();else if(o?.route===a)try{s(o)}catch(l){console.warn(`A listener for the route ${a} failed.`,l)}return()=>e.get(a)?.delete(s)},navigate(a){let s=a.startsWith("#")?a:`#${a}`;t.location.hash===s?i():t.location.hash=s},clear(a){o?.route===a&&(t.history.replaceState(null,"",t.location.pathname+t.location.search),o=null,r=null,n(a,null))},replace(a){let s=a.startsWith("#")?a:`#${a}`;t.history.replaceState(null,"",t.location.pathname+t.location.search+s),o=xc(s),r=null},get current(){return o}}}var du="./api/portal/extensions",uu=Object.freeze({h:B,icon:Ar,iconButton:Cr,button:gc,formatTime:mc,uniqueId:ho});function pu(){let t=new URL("./extensions/host.css",document.baseURI).href;[...document.styleSheets].some(e=>e.href===t)||document.head.append(B("link",{rel:"stylesheet",href:t}))}async function hu(){try{let t=await fetch(new URL(du,document.baseURI),{headers:{Accept:"application/json"}});return!t.ok||!(t.headers.get("content-type")??"").includes("json")?{extensions:[]}:await t.json()}catch{return{extensions:[]}}}function fu({provider:t,problem:e}){let o=`${t}: `;return B("li",{},B("code",{},t),": ",e.startsWith(o)?e.slice(o.length):e)}function gu(t){let e=t.refused,o=document.querySelector("main");if(!o||e.length===0)return;let r=e.length,n=B("fluent-message-bar",{intent:"warning",layout:"multiline",role:"status","data-extension-notice":"refused"},B("span",{slot:"icon"},Ar("warning")),B("div",{class:"ext-refused"},B("strong",{class:"ext-refused-title"},`${r} ${r===1?"service":"services"} could not add to the portal`),B("p",{class:"ext-refused-explain"},"The other services and the portal are not affected. Each line below says what to correct in that service's portal declaration."),B("ul",{class:"ext-refused-list"},e.map(fu)))),i=o.querySelector(":scope > aside[role='note']");i?i.after(n):o.prepend(n)}async function mu(){let t=document.querySelector("header");if(!t)return{registry:Fn(null),settled:Promise.resolve()};pu();let e=Fn(await hu());for(let m of e.problems)console.warn(`Portal extensions: ${m}`);gu(e);let o=yc(),r=B("div",{class:"ext-overlays"}),n=B("div",{id:"ext-live",class:"ext-visually-hidden",role:"status","aria-live":"polite"});document.body.append(r,n);let i=m=>{n.textContent="",queueMicrotask(()=>{n.textContent=m})},a=new Map;function s(m){let y=new URL(m.module,document.baseURI);if(y.origin!==location.origin)return Promise.reject(new Error("A module must come from the portal's own origin."));if(!a.has(y.href)){let F=import(y.href);F.catch(()=>a.delete(y.href)),a.set(y.href,F)}return a.get(y.href)}let l=Object.freeze({fetch(m,y){return fetch(pc(m,document.baseURI),y)}}),d=new Set(["resource"]),c=m=>{if(d.has(m))throw new Error(`The route ${m} is the portal's own.`);return m},f=(m,y={})=>Object.freeze({provider:m.provider,api:l,ui:uu,announce:i,navigate:F=>o.navigate(F),routes:Object.freeze({listen:(F,k)=>o.listen(c(F),k),clear:F=>o.clear(c(F))}),overlay:F=>(r.append(F),()=>F.remove()),...y}),x=vc({registry:e,loadModule:s,contextFor:f,overlay:m=>r.append(m),router:o});o.listen("resource",m=>m?x.open(m):x.close());let h=[];if(e.headerActions.length>0){let m=B("div",{class:"ext-header-tools"});t.append(m);for(let y of e.headerActions){let F=B("div",{class:"ext-slot",dataset:{extensionSlot:`${y.provider}/${y.id}`}});m.append(F),h.push((async()=>{try{let k=await s(y);if(typeof k.mount!="function")throw new Error("The module exports no mount function.");await k.mount(F,f(y))}catch(k){console.warn(`The header action ${y.provider}/${y.id} could not load.`,k),F.setAttribute("role","status"),F.replaceChildren(B("span",{class:"ext-unavailable",title:String(k?.message??k)},`${y.label} is unavailable`))}})())}}return o.start(),{registry:e,router:o,settled:Promise.all(h),openResource({id:m,type:y="",name:F=""}){o.navigate(`#resource?${new URLSearchParams({id:m,type:y,name:F})}`)}}}var Tr={started:void 0,ready:void 0,registry:void 0,openResource:void 0};window.portalExtensions=Tr;var kc=mu().then(t=>(Object.assign(Tr,{registry:t.registry,openResource:t.openResource}),t));Tr.started=kc.then(()=>{});Tr.ready=kc.then(t=>t.settled).then(()=>{});})();
