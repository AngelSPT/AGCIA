//! Vocabulario local complementario al índice de identificadores del documento.
//! Cada bloque está en orden de preferencia. Las señales de framework son heurísticas
//! sobre la muestra acotada del editor, sin recorrer el proyecto ni ejecutar herramientas.

const JS: &str = "const function return async await import export default from class extends constructor
    this super static new let var if else for while do switch case break continue try catch finally throw
    typeof instanceof delete void yield in of true false null undefined Promise Array Object String
    Number Boolean Date Error Math Map Set JSON RegExp Symbol BigInt Intl URL URLSearchParams FormData
    console log warn error parse stringify keys entries values assign isArray fromEntries hasOwn
    map filter reduce forEach find findIndex some every includes push pop slice splice join sort
    split trim replace startsWith endsWith toLowerCase toUpperCase length then catch resolve reject
    setTimeout clearTimeout setInterval clearInterval fetch";
const DOM: &str = "addEventListener removeEventListener document window querySelector
    querySelectorAll getElementById createElement appendChild localStorage";
const TS: &str =
    "interface type string number boolean unknown any never void readonly extends implements
    enum public private protected abstract declare namespace keyof infer satisfies as asserts is
    Record Partial Required Readonly Pick Omit Exclude Extract NonNullable Parameters ReturnType
    Awaited ReadonlyArray ArrayLike HTMLElement EventTarget";
const HTML: &str = "div span section header footer main article aside h1 h2 h3 p a button form input
    label textarea select option img nav ul li ol table thead tbody tr td th strong canvas video audio
    details summary template slot html head body title meta link script style class id name type value
    href src alt target rel disabled required placeholder checked action method for width height
    content charset viewport lang role aria-label aria-hidden tabindex autocomplete loading";
const CSS: &str = "display flex grid block inline inline-flex inline-block flex-direction flex-wrap
    flex-grow flex-shrink flex-basis justify-content align-items align-self align-content gap row-gap
    grid-template-columns grid-template-rows grid-column grid-row position relative absolute fixed sticky
    top left right bottom inset z-index width height min-width max-width min-height max-height margin
    margin-top margin-left margin-right margin-bottom padding padding-top padding-left padding-right
    padding-bottom box-sizing border-box border border-color border-width border-radius outline
    background background-color background-image background-size background-position color transparent
    box-shadow opacity overflow overflow-x overflow-y hidden visible cursor pointer pointer-events
    font-family font-size font-weight font-style line-height text-align text-decoration white-space
    transform translate rotate scale animation transition transition-duration animation-duration object-fit content
    center space-between auto none solid important media keyframes hover focus root before after";
const REACT: &str = "useState useEffect useRef useMemo useCallback useContext useReducer useId useLayoutEffect
    useTransition useDeferredValue useSyncExternalStore useImperativeHandle useDebugValue useActionState
    useOptimistic React Component Fragment Suspense createContext createElement forwardRef memo lazy
    ReactNode ReactElement PropsWithChildren FC children props key ref";
const VUE: &str = "defineProps defineEmits defineModel defineExpose defineOptions withDefaults ref reactive
    computed watch watchEffect onMounted onUnmounted onBeforeMount onBeforeUnmount nextTick shallowRef
    toRef toRefs provide inject defineComponent createApp useRouter useRoute v-if v-else v-else-if
    v-show v-model v-for v-bind v-on v-slot v-html v-text";
const SVELTE: &str = "onMount onDestroy tick createEventDispatcher getContext setContext writable readable
    derived $state $derived $effect $props $bindable $inspect $host each await then catch html render snippet";
const ANGULAR: &str =
    "Component Injectable NgModule Input Output EventEmitter OnInit OnDestroy ngOnInit
    ngOnDestroy inject signal computed effect ViewChild ChangeDetectionStrategy standalone selector
    templateUrl styleUrls providers imports CommonModule HttpClient Observable subscribe pipe";
const PHP: &str = "function return public private protected static abstract final readonly class interface
    trait extends implements namespace use new self parent const echo print isset empty array require
    require_once include include_once if else elseif endif foreach endforeach as for while do switch case
    break continue default match try catch finally throw yield true false null bool int string float
    mixed void callable count strlen explode implode in_array array_map array_filter json_encode
    json_decode Exception $this $_GET $_POST $_SERVER $_SESSION";
const LARAVEL: &str = "Route Request Response Controller Model Migration Schema Blueprint Illuminate
    Middleware Artisan Eloquent HasFactory fillable guarded casts hidden belongsTo hasMany hasOne
    belongsToMany where findOrFail firstOrFail validate redirect view route auth middleware resource";
const CSHARP: &str = "using namespace class interface struct record enum public private protected internal
    static sealed abstract partial virtual override readonly async await Task ValueTask return new this
    base get set init value event delegate var bool string int float decimal double long void object
    null true false if else switch case default break continue for foreach in while try catch finally
    throw yield is as typeof nameof out ref params Console WriteLine List Dictionary IEnumerable
    IQueryable Select Where OrderBy ToList FirstOrDefault Add Count Length Exception CancellationToken";
const ANDROID: &str = "Activity MainActivity ComponentActivity AppCompatActivity Fragment Context Intent
    Bundle View ViewGroup ViewModel LiveData MutableLiveData RecyclerView LayoutInflater Toast Log
    onCreate savedInstanceState onStart onResume onPause onStop onDestroy setContentView findViewById
    startActivity setOnClickListener getString applicationContext";
const COMPOSE: &str = "Composable Modifier remember rememberSaveable mutableStateOf mutableIntStateOf
    collectAsState LaunchedEffect DisposableEffect rememberCoroutineScope setContent MaterialTheme
    Scaffold Surface Column Row Box LazyColumn LazyRow Text TextField Button Icon Image Spacer
    Alignment Arrangement fillMaxSize fillMaxWidth padding size background onClick contentDescription
    horizontalAlignment verticalArrangement Preview";
const GRADLE: &str = "plugins dependencies repositories implementation testImplementation androidTestImplementation
    compileOnly runtimeOnly api project id alias version google mavenCentral tasks register buildscript
    pluginManagement dependencyResolutionManagement rootProject include android namespace compileSdk
    defaultConfig applicationId minSdk targetSdk versionCode versionName buildTypes release debug
    buildFeatures compose compileOptions kotlinOptions jvmTarget";
const SHELL: &str =
    "echo printf export source local readonly declare function return exit set unset
    if then else elif fi case esac for in while until do done break continue read test exec shift
    trap wait command alias cd pwd mkdir chmod grep find sed awk sort head tail xargs curl";
const SQL: &str = "SELECT FROM WHERE INSERT INTO VALUES UPDATE SET DELETE CREATE TABLE INDEX UNIQUE
    PRIMARY KEY FOREIGN REFERENCES ALTER ADD DROP VIEW AS AND OR NOT NULL TRUE FALSE IS LIKE IN
    BETWEEN EXISTS DISTINCT ORDER BY GROUP HAVING ASC DESC LIMIT OFFSET JOIN ON LEFT RIGHT INNER
    OUTER FULL CROSS UNION ALL WITH RECURSIVE CASE WHEN THEN ELSE END COUNT SUM MAX MIN AVG
    COALESCE CAST VARCHAR TEXT INTEGER BOOLEAN TIMESTAMP DEFAULT CONSTRAINT CHECK RETURNING
    BEGIN COMMIT ROLLBACK";

type Blocks = Vec<&'static str>;

/// Se reconoce el nombre de módulo entre comillas, también en subrutas como react/jsx-runtime.
fn module(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(i, _)| {
        text[..i].ends_with(['\'', '"'])
            && matches!(
                text.as_bytes().get(i + name.len()),
                Some(b'\'' | b'"' | b'/')
            )
    })
}

fn web(words: &mut Blocks, lang: &str, file: &str, text: &str) {
    if file.ends_with(".json5") {
        words.push("true false null Infinity NaN");
        return;
    }
    let ts = matches!(lang, "TypeScript" | "TypeScriptReact" | "TSX" | "Astro")
        || text.contains("lang=\"ts\"")
        || text.contains("lang='ts'");
    let vue = lang == "Vue Component" || module(text, "vue");
    let svelte = lang == "Svelte" || module(text, "svelte");
    let next = module(text, "next") || file.starts_with("next.config.");
    let native = module(text, "react-native");
    let react = next
        || native
        || matches!(lang, "TypeScriptReact" | "TSX" | "JSX" | "MDX")
        || file.ends_with(".jsx")
        || module(text, "react");
    if next {
        words.push(
            "NextRequest NextResponse NextPage Metadata generateMetadata generateStaticParams
            getServerSideProps getStaticProps useRouter useParams usePathname useSearchParams
            notFound redirect revalidatePath Link Image",
        );
    }
    if module(text, "react-router") || module(text, "react-router-dom") {
        words.push("BrowserRouter Route Routes Link NavLink Outlet Navigate useNavigate useParams useLocation");
    }
    if module(text, "nuxt") || file.starts_with("nuxt.config.") || text.contains("definePageMeta(")
    {
        words.push(
            "defineNuxtConfig definePageMeta useAsyncData useFetch useHead useRuntimeConfig
            navigateTo NuxtLink NuxtPage NuxtLayout",
        );
    }
    if module(text, "$app") || module(text, "@sveltejs/kit") {
        words.push("load actions page navigating goto invalidate redirect error fail enhance");
    }
    if native {
        words.push(
            "View Text StyleSheet TextInput TouchableOpacity Pressable ScrollView FlatList
            SafeAreaView Image Button Platform onPress onChangeText",
        );
    }
    if react {
        words.push(REACT);
        if !native {
            words.push(
                "className htmlFor onClick onChange onSubmit onFocus onBlur onKeyDown
                preventDefault FormEvent ChangeEvent MouseEvent",
            );
        }
    }
    if vue {
        words.push(VUE);
    }
    if svelte {
        words.push(SVELTE);
    }
    if lang == "Astro" {
        words.push("Astro props params request redirect slots getStaticPaths Fragment");
    }
    if module(text, "@angular") || file.ends_with(".component.ts") {
        words.push(ANGULAR);
    }
    if module(text, "@nestjs") {
        words.push(
            "Injectable Controller Module Get Post Put Delete Body Param Query UseGuards
            NestFactory BadRequestException NotFoundException",
        );
    }
    if module(text, "express") {
        words.push(
            "express Router Request Response NextFunction listen use get post put patch
            delete send status json params body query next",
        );
    }
    if text.contains("@odoo") {
        words.push(
            "Component useState onWillStart onMounted onWillUnmount useRef useService
            useBus registry patch markup xml template props setup orm action notification",
        );
    }
    if file.contains(".test.") || file.contains(".spec.") || module(text, "vitest") {
        words.push(
            "describe it test expect beforeEach afterEach beforeAll afterAll toBe toEqual
            toHaveBeenCalled toBeTruthy toThrow",
        );
    }
    if matches!(lang, "Vue Component" | "Svelte" | "Astro" | "MDX" | "EJS") || (react && !native) {
        words.push(HTML);
    }
    if matches!(lang, "Vue Component" | "Svelte" | "Astro") && text.contains("<style") {
        words.push(CSS);
    }
    if ts {
        words.push(TS);
    }
    if matches!(file.rsplit('.').next(), Some("cjs" | "cts" | "mjs" | "mts"))
        || text.contains("require(")
        || text.contains("node:")
        || text.contains("process.")
    {
        words.push(
            "require module exports process env argv Buffer __dirname __filename readFile
            writeFile readFileSync writeFileSync createServer",
        );
    }
    words.push(JS);
    if !native {
        words.push(DOM);
    }
}

fn python(words: &mut Blocks, file: &str, text: &str) {
    if file == "__manifest__.py" {
        words.push(
            "name summary description author license depends data demo assets installable
            application auto_install category version website",
        );
    }
    if text.contains("import odoo")
        || text.contains("from odoo")
        || text.contains("fields.Many2one")
        || text.contains("@api.depends")
    {
        words.push("models fields api Model TransientModel AbstractModel _name _inherit _description
            _order _rec_name _sql_constraints depends onchange constrains model model_create_multi
            Char Text Html Integer Float Monetary Date Datetime Boolean Many2one One2many Many2many
            Selection Binary Image Reference string required readonly store related compute inverse
            default tracking domain company_id env context with_context sudo ensure_one browse search
            search_count create write unlink mapped filtered ValidationError UserError");
    }
    if text.contains("import fastapi") || text.contains("from fastapi") {
        words.push(
            "FastAPI APIRouter Depends HTTPException Request Response Query Path Body Header
            UploadFile File Form BackgroundTasks status get post put patch delete include_router
            response_model status_code BaseModel Field",
        );
    }
    if text.contains("import django") || text.contains("from django") {
        words.push(
            "models Model CharField ForeignKey DateTimeField TextField BooleanField IntegerField
            ManyToManyField CASCADE objects filter exclude order_by get_or_create save HttpResponse
            JsonResponse render redirect get_object_or_404 urlpatterns path include views forms",
        );
    }
    if text.contains("from flask") || text.contains("import flask") {
        words.push(
            "Flask Blueprint route request jsonify render_template url_for redirect session abort",
        );
    }
    if text.contains("from sqlalchemy") || text.contains("import sqlalchemy") {
        words.push("Session create_engine select filter_by relationship mapped_column Mapped DeclarativeBase
            Column Integer String ForeignKey execute scalars commit rollback");
    }
    if text.contains("import pytest") || file.starts_with("test_") || file.ends_with("_test.py") {
        words.push("pytest fixture mark parametrize raises monkeypatch tmp_path assert");
    }
    words.push(
        "def class return import from as self __init__ __name__ print if else elif for in while
        with try except finally raise pass break continue async await yield lambda match case True
        False None and or not is assert del global nonlocal len range enumerate zip isinstance type
        hasattr getattr setattr repr frozenset filter map reversed sorted
        str int float bool bytes list dict tuple set sum max min any all open input
        property staticmethod classmethod super Exception ValueError TypeError RuntimeError append
        extend join split strip replace items keys values get format",
    );
}

fn jvm(words: &mut Blocks, lang: &str, file: &str, text: &str) {
    if file.ends_with(".gradle") || file.ends_with(".gradle.kts") {
        words.push(GRADLE);
    }
    if text.contains("androidx.compose") || text.contains("@Composable") {
        words.push(COMPOSE);
    }
    if text.contains("import android")
        || text.contains("Activity(")
        || file.ends_with("activity.kt")
        || file.ends_with("activity.java")
        || text.contains("@Composable")
    {
        words.push(ANDROID);
    }
    if text.contains("org.springframework") || text.contains("@RestController") {
        words.push(
            "SpringApplication SpringBootApplication RestController Controller Service Repository
            Component Autowired RequestMapping GetMapping PostMapping RequestParam PathVariable
            RequestBody ResponseEntity Transactional Configuration Bean",
        );
    }
    match lang {
        "Kotlin" => words.push(
            "fun val var when object companion data sealed internal override suspend
            inline lateinit const init typealias by is as in out it null println arrayOf
            listOf mutableListOf mapOf setOf let also apply run with takeIf forEach map filter
            String Int Long Double Float Boolean Unit Any List MutableList Map Set Pair",
        ),
        "Java" | "Groovy" => {
            if lang == "Groovy" {
                words.push("def println each collect findAll");
            }
            words.push("static void main String System println implements extends throws new final
                protected default instanceof synchronized transient native long double boolean int
                float char byte short switch case null import ArrayList List HashMap Map Set Optional
                Integer Boolean StringBuilder Override Exception RuntimeException equals hashCode
                toString get set add size stream filter collect");
        }
        _ => {}
    }
    words.push(
        "package import class interface enum public private abstract final this super
        return if else for while do break continue try catch finally throw true false",
    );
}

fn xml(words: &mut Blocks, file: &str, text: &str) {
    if file == "androidmanifest.xml"
        || text.contains("schemas.android.com")
        || text.contains("android:")
    {
        words.push("android xmlns manifest application activity service receiver intent-filter action
            category uses-permission name exported label theme icon resources string color style item
            LinearLayout FrameLayout ConstraintLayout TextView EditText Button ImageView RecyclerView
            layout_width layout_height layout_margin match_parent wrap_content orientation gravity
            id text textSize textColor background padding visibility");
    }
    if file.ends_with(".qweb")
        || text.contains("<odoo")
        || text.contains("<templates")
        || text.contains("t-name=")
    {
        words.push("odoo data record field model name ref eval arch template tree list form group sheet
            notebook page search filter domain context menuitem xpath position inherit_id string widget
            invisible required readonly t-name t-if t-else t-foreach t-as t-key t-set t-value t-out
            t-esc t-call t-inherit t-att-class");
    }
    if file.ends_with(".csproj") {
        words.push(
            "Project Sdk PropertyGroup ItemGroup PackageReference Include Version TargetFramework
            Nullable ImplicitUsings OutputType ProjectReference",
        );
    }
    if file == "pom.xml" {
        words.push(
            "project groupId artifactId version dependencies dependency scope
        packaging properties build plugins plugin configuration",
        );
    }
    if file.ends_with(".svg") {
        words.push("svg viewBox path circle rect fill stroke width height transform");
    }
    words.push("xml version encoding xmlns name id value type");
}

/// Devuelve bloques estáticos para separar por espacios. Si no hay coincidencia se
/// siguen ofreciendo los identificadores del documento desde el motor de completado.
pub(super) fn vocabulary(language: &str, path: &str, context: &str) -> Vec<&'static str> {
    let file = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    let mut words = Vec::new();
    match language {
        "JavaScript" | "JavaScript (Babel)" | "JavaScript (Rails)" | "TypeScript"
        | "TypeScriptReact" | "TSX" | "JSX" | "Vue Component" | "Svelte" | "Astro" | "MDX"
        | "EJS" => web(&mut words, language, &file, context),
        "CSS" | "SCSS" | "Sass" | "Less" | "Stylus" => {
            if matches!(language, "Sass" | "SCSS") {
                words.push("mixin include extend use forward import function return each");
            }
            words.push(CSS);
        }
        "HTML"
        | "HTML (Tcl)"
        | "HTML (Erlang)"
        | "HTML (Rails)"
        | "HTML (ASP)"
        | "HTML (EEx)"
        | "HTML (Jinja2)"
        | "HTML (Twig)"
        | "Jinja2"
        | "Django"
        | "Handlebars"
        | "Java Server Page (JSP)" => {
            if file.ends_with(".component.html") || context.contains("*ng") {
                words.push(
                    "ngIf ngFor ngClass ngStyle ngModel routerLink formGroup formControlName",
                );
            }
            if matches!(
                language,
                "HTML (Jinja2)" | "HTML (Twig)" | "Jinja2" | "Django"
            ) || context.contains("{%")
            {
                words.push(
                    "extends include block endblock for endfor if else endif filter set csrf_token",
                );
            }
            if language == "Handlebars" {
                words.push("each unless if else with lookup");
            }
            if context.contains("<script") {
                words.push(JS);
                words.push(DOM);
            }
            if context.contains("<style") {
                words.push(CSS);
            }
            words.push(HTML);
        }
        "XML" => xml(&mut words, &file, context),
        "Python" => python(&mut words, &file, context),
        "PHP" | "PHP Source" | "Blade" => {
            if language == "Blade" || file.ends_with(".blade.php") {
                words.push(
                    "extends section endsection yield include csrf foreach endforeach
                    if elseif else endif auth endauth component slot",
                );
                words.push(HTML);
                words.push(LARAVEL);
            } else if context.contains("Illuminate\\") || context.contains("Route::") {
                words.push(LARAVEL);
            }
            words.push(PHP);
        }
        "Java" | "Groovy" | "Kotlin" => jvm(&mut words, language, &file, context),
        "Dart" => {
            if context.contains("package:flutter/") || context.contains("Widget") {
                words.push("Widget StatelessWidget StatefulWidget BuildContext State createState setState
                    initState dispose build mounted runApp MaterialApp ThemeData Scaffold AppBar
                    Container Center Column Row Padding EdgeInsets SizedBox Expanded ListView Text
                    TextStyle Icon ElevatedButton Navigator MaterialPageRoute onPressed children child");
            }
            words.push("import export library part class extends implements abstract final const late
                required override mixin with enum static factory void main return this super new var
                dynamic null true false if else switch case for in while break continue try catch
                finally throw async await yield Future Stream int double num bool String List Map Set
                print toString map where toList");
        }
        "Swift" => {
            if context.contains("import SwiftUI") {
                words.push(
                    "View body State Binding ObservedObject EnvironmentObject NavigationStack
                    VStack HStack ZStack Button Text Image List ForEach padding foregroundStyle",
                );
            }
            words.push(
                "func let var class struct enum protocol extension import public private
                internal static override init deinit guard if else for in while switch case default
                return throws try catch async await self nil true false String Int Bool Double Array
                Dictionary Optional print",
            );
        }
        "C" | "C++" | "CMake C Header" | "CMake C++ Header" | "Objective-C" | "Objective-C++" => {
            if language.contains("++") {
                words.push("class public private protected template typename namespace using constexpr
                    consteval virtual override friend explicit this nullptr new delete try catch throw
                    noexcept auto static_cast std string vector array map unordered_map optional
                    unique_ptr shared_ptr make_unique make_shared move forward cout endl push_back
                    emplace_back size begin end");
            }
            if language.starts_with("Objective") {
                words.push(
                    "interface implementation protocol property nonatomic strong weak NSString
                    NSObject NSArray NSDictionary self nil alloc init",
                );
            }
            words.push(
                "include define ifdef endif static const extern inline volatile struct union
                enum typedef sizeof unsigned signed void int char float double long short bool true
                false return if else for while do switch case default break continue NULL size_t
                main printf snprintf malloc calloc realloc free memset memcpy strlen",
            );
        }
        "C#" | "Razor" => {
            if language == "Razor" {
                words.push(
                    "page model inject inherits RenderBody section code bind onclick Parameter",
                );
                words.push(HTML);
            }
            if context.contains("Microsoft.AspNetCore") || context.contains("ControllerBase") {
                words.push(
                    "ApiController Route HttpGet HttpPost FromBody IActionResult ControllerBase
                    Ok NotFound BadRequest WebApplication CreateBuilder MapGet MapPost",
                );
            }
            words.push(CSHARP);
        }
        "Ruby" | "Ruby on Rails" | "Ruby Haml" | "Ruby Slim" => {
            if language == "Ruby on Rails"
                || context.contains("ApplicationRecord")
                || context.contains("ApplicationController")
                || context.contains("ActiveRecord")
            {
                words.push(
                    "belongs_to has_many has_one validates scope before_action params render
                    redirect_to respond_to resources routes",
                );
            }
            words.push(
                "def end class module require include attr_accessor attr_reader self return
                do unless if else elsif while for in case when begin rescue ensure yield raise nil
                true false puts each map select new initialize private protected",
            );
        }
        "INI" => {
            if file.starts_with("odoo") || context.contains("addons_path") {
                words.push(
                    "options addons_path db_host db_port db_user db_password db_name dbfilter
                    http_port gevent_port data_dir logfile log_level workers proxy_mode list_db",
                );
            }
            if file == ".editorconfig" {
                words.push(
                    "root charset indent_style indent_size tab_width end_of_line
                    trim_trailing_whitespace insert_final_newline",
                );
            }
            words.push("true false");
        }
        "YAML" => {
            if file.contains("compose") || context.contains("services:") {
                words.push(
                    "services image build context dockerfile container_name command environment
                    env_file ports volumes networks restart depends_on healthcheck",
                );
            }
            if file.starts_with("pubspec.") {
                words.push(
                    "name description version environment sdk dependencies dev_dependencies
                    flutter assets fonts uses-material-design",
                );
            }
            if context.contains("apiVersion:") {
                words.push(
                    "apiVersion kind metadata name namespace labels spec containers image ports
                    replicas selector template resources",
                );
            }
            if context.contains("jobs:")
                || path.contains(".github/workflows/")
                || path.contains(".github\\workflows\\")
            {
                words.push(
                    "name on push pull_request jobs steps runs-on uses with run env permissions",
                );
            }
            words.push("true false null");
        }
        "JSON" => {
            if file == "package.json" {
                words.push(
                    "name version private description type main exports scripts dependencies
                    devDependencies peerDependencies engines packageManager build test start dev",
                );
            } else if file.starts_with("tsconfig") || file == "jsconfig.json" {
                words.push(
                    "compilerOptions target module moduleResolution strict jsx noEmit outDir
                    baseUrl paths include exclude types extends",
                );
            }
            words.push("true false null");
        }
        "TOML" => {
            if file == "cargo.toml" {
                words.push(
                    "package workspace dependencies dev-dependencies build-dependencies features
                    default-features version edition name path optional members profile release",
                );
            } else if file == "pyproject.toml" {
                words.push(
                    "project name version requires-python dependencies optional-dependencies
                    build-system requires build-backend tool",
                );
            }
            words.push("true false");
        }
        _ => words.extend(keywords(language)),
    }
    words
}

/// Gramáticas con un solo bloque de palabras clave independiente del contexto.
fn keywords(language: &str) -> Option<&'static str> {
    Some(match language {
        "Rust" => "fn let mut pub struct impl enum trait use mod match self Self crate super
            const static type where as move ref dyn async await unsafe extern macro_rules return if
            else loop while for in break continue true false bool char str usize isize i32 i64 u8
            u16 u32 u64 f32 f64 String Vec HashMap HashSet Box Arc Rc Mutex Option Result Some None
            Ok Err derive Debug Clone Copy Default From Into Iterator Display PartialEq println format vec
            assert assert_eq new default clone to_string to_owned unwrap unwrap_or unwrap_or_default
            expect iter iter_mut into_iter enumerate collect map filter filter_map and_then push len
            is_empty contains insert remove as_ref as_mut",
        "Go" => "package import func main return type struct interface var const range
            for if else switch case default break continue defer go chan select map make append
            len cap delete close nil true false string bool int int64 byte rune float64 error
            panic recover fmt Println Printf Sprintf Errorf context Context http Request ResponseWriter",
        "SQL" | "SQL (Rails)" => SQL,
        "GraphQL" => "query mutation subscription type interface input enum scalar union
            fragment extend implements schema directive on Query Mutation Subscription ID String
            Boolean Float Int true false null",
        "Protocol Buffer" | "Protocol Buffer (TEXT)" => "syntax package import option message
            enum service rpc returns repeated optional reserved oneof string bytes int32 int64 bool map",
        "Bourne Again Shell (bash)" | "Shell-Unix-Generic" | "commands-builtin-shell-bash" => SHELL,
        "Fish" => "function end set if else for in while switch case return break continue
            test read string echo printf source status command contains alias",
        "PowerShell" => "function param foreach if else elseif while return switch try catch
            finally throw $true $false $null $env Write-Host Write-Output Write-Error Get-ChildItem
            Get-Content Set-Content Test-Path Join-Path Select-Object Where-Object ForEach-Object
            Get-Process Get-Command New-Item Copy-Item Set-Location Invoke-RestMethod ConvertFrom-Json",
        "Batch File" => "echo off set setlocal endlocal call goto exit if else for do in
            errorlevel pause pushd popd copy mkdir",
        "Dockerfile" | "Dockerfile (with bash)" => "FROM AS RUN CMD COPY WORKDIR EXPOSE
            ENV ARG ENTRYPOINT ADD USER LABEL VOLUME HEALTHCHECK SHELL ONBUILD STOPSIGNAL",
        "Terraform" | "JSON (Terraform)" => "terraform provider resource variable module
            data output locals source version type default description sensitive depends_on for_each",
        "CMake" | "CMakeCommands" => "cmake_minimum_required project set find_package
            add_library add_executable add_subdirectory target_link_libraries target_include_directories
            target_compile_options install if endif function endfunction",
        "nginx" => "server listen server_name location root index proxy_pass proxy_set_header
            include try_files access_log error_log upstream http return rewrite",
        "Gomod" => "module go require replace exclude retract toolchain",
        "Lua" => "local function return end if then else elseif for in do while repeat
            until break true false nil and or not require print pairs ipairs table string math",
        "Scala" => "val var def class object trait case import package extends with match
            override implicit given using sealed final yield for map flatMap Option Some None List",
        "Elixir" => "defmodule def defp defstruct defmacro do end fn cond case with when
            else try rescue alias import require use true false nil Enum Map IO inspect",
        "R" | "R Console" => "function return library require vector matrix
            list factor if else for in while repeat next break TRUE FALSE NULL print summary plot
            mean length names nrow ncol",
        "Julia" => "function return end if else elseif in for while struct mutable type
            using import module export begin true false nothing println length collect",
        "Haskell" | "Literate Haskell" | "PureScript" | "Idris" => "module import where let in case of do data type
            instance class deriving newtype qualified as if then else Just Nothing Maybe Either",
        "F#" | "OCaml" | "OCamllex" | "OCamlyacc" | "camlp4" => "let rec type match with function fun open module mutable
            if then else in try raise Some None true false",
        "Zig" => "const var fn pub return struct enum union packed error try catch defer
            errdefer comptime if else while for switch break continue null undefined bool usize void",
        "GDScript (Godot Engine)" => "extends class_name func var const signal export onready
            _ready _process _physics_process _input delta self return if else elif for in while
            get_node preload instantiate add_child Vector2 Vector3 Node2D Node3D",
        "Solidity" => "pragma solidity contract function public private external internal
            view pure payable returns mapping uint256 address memory storage calldata require event emit",
        "Clojure" => "def defn ns require import let fn if when cond do loop recur try
            catch finally throw true false nil map filter reduce assoc dissoc update merge println",
        "Lisp" | "Racket" => "lambda let quote cond if and or not apply map list cons car cdr eq",
        "D" => "module import public private class struct enum interface template auto scope
            static const immutable alias string int void main return foreach if else switch case writeln",
        "Ada" => "procedure package function return is begin end type record range integer
            constant with use exception when others if then else elsif case loop while for",
        "Pascal" => "program unit uses interface implementation procedure function begin end
            var const type record class array integer string boolean if then else for to do while repeat until",
        "Perl" => "use strict warnings package sub my our local return undef unless elsif
            foreach while next last print say die chomp scalar push split join keys values",
        "Tcl" => "set proc puts expr if then elseif else switch foreach while return namespace",
        "AWK" => "BEGIN END function return printf print getline match split substr sub gsub
            length index for while if else next exit NR NF FS OFS",
        "Erlang" => "module export import include record define spec case of end receive
            after when if fun try catch throw error spawn self true false",
        "Elm" => "module exposing import type alias let in case of if then else Html Cmd Msg
            Model init update view String Int Float Bool Maybe Just Nothing",
        "SML" => "val fun structure signature type datatype exception case of let in end",
        "Lean 4" => "import open theorem lemma def example where by exact intro simp induction",
        "Nim" => "proc func type object template var const let import return echo string int
            bool seq nil if elif else when case of while for in",
        "Odin" => "package import proc struct enum union defer return if else for in switch case",
        "ActionScript" => "package import class extends implements var function
            return static public private protected this new void String Number Boolean Array",
        "AppleScript" => "tell application end set to repeat with return on if then else try",
        "ASP" => "Dim Set If Then Else End Function Sub For Each Next Response Request Server",
        "CFML" | "CFML Script" | "CFML Script (Tags)" => "component property function return
            public private required var argument queryExecute writeOutput structNew arrayNew",
        "CoffeeScript" | "LiveScript" => "class extends super new return if then else unless
            switch when for in of while until loop try catch finally true false null and or not is isnt",
        "Crystal" => "def end class module struct enum alias require include return yield
            if else elsif unless case when begin rescue nil true false puts String Array Hash",
        "Fortran (Fixed Form)" | "Fortran (Modern)" | "OpenMP (Fortran)" => "program module
            implicit none use contains subroutine function result intent integer real logical character
            allocatable allocate deallocate if then else do while select case print write read end",
        "MATLAB" => "function end if elseif else switch case otherwise for while break
            continue return try catch classdef properties methods size length zeros ones figure plot disp",
        "TeX" | "LaTeX" => "documentclass usepackage begin end document section subsection
            title author maketitle textbf textit item includegraphics caption label ref cite bibliography",
        "BibTeX" => "article book inproceedings title author journal publisher volume year pages doi",
        "Typst" | "Typst Code" => "let set show import include if else for in while return
            text heading page align table grid figure image math bibliography cite",
        "GLSL" => "version precision highp mediump layout uniform attribute varying in out
            void main float int bool vec2 vec3 vec4 mat3 mat4 sampler2D gl_Position texture normalize mix",
        "WGSL" => "fn let var const struct return vertex fragment compute location builtin
            group binding position vec2 vec3 vec4 f32 u32 i32 textureSample",
        "VHDL" => "library use entity architecture signal port map process begin end std_logic
            std_logic_vector rising_edge if then elsif else when others",
        "Verilog" | "SystemVerilog" => "module endmodule input output wire reg parameter
            assign always posedge negedge begin end if else case endcase",
        "ARM Assembly" => "mov add sub cmp ldr str push pop bl bx bne beq",
        "x86_64 Assembly" => "mov lea add sub cmp push pop call ret test xor jmp jne rax rbx rcx rdx",
        "QML" => "import property signal function Item Rectangle Text Image MouseArea anchors
            fill parent width height color visible onClicked",
        "VimL" => "function endfunction let set if endif call command autocmd augroup",
        "Vyper" => "external internal view pure payable def event struct uint256 address
            self return assert raise log public",
        "Nix" => "let in with rec inherit import if then else true false null builtins
            derivation stdenv mkDerivation packages inputs outputs buildInputs",
        "Puppet" => "class define include require node file package service ensure notify subscribe",
        "Rego" => "package import default allow deny input data if else some every in not",
        "jsonnet" => "local function import importstr self super true false null if then else std",
        "JQ" => "select map map_values keys values length sort sort_by group_by unique join split
            to_entries from_entries with_entries if then else end",
        "Graphviz (DOT)" => "digraph graph node edge label color shape rankdir style fillcolor",
        "Makefile" => "PHONY SHELL include ifdef ifndef endif ifeq ifneq else define endef
            export override wildcard foreach patsubst addprefix addsuffix",
        "Ninja" => "rule build command description pool default include subninja",
        "DotENV" => "export true false localhost PORT HOST DEBUG DATABASE_URL NODE_ENV",
        "Apache Conf" => "VirtualHost ServerName DocumentRoot Directory AllowOverride
            Require RewriteEngine RewriteCond RewriteRule ProxyPass",
        "HTTP Request and Response" => "GET POST PUT PATCH DELETE OPTIONS HEAD HTTP Accept
            Authorization Bearer Content-Type User-Agent Cache-Control",
        "LLVM" => "define declare global private internal constant void ptr load store call alloca
            getelementptr ret add sub mul phi br switch trunc zext icmp select",
        "NSIS" => "Name OutFile InstallDir Section SectionEnd Function FunctionEnd SetOutPath
            File WriteUninstaller CreateShortcut MessageBox RequestExecutionLevel",
        "Robot Framework" => "Settings Variables Keywords Test Cases Library Documentation
            Resource Arguments Tags Suite Setup Teardown Template Timeout RETURN IF ELSE END FOR",
        "TestBox" => "describe it expect beforeEach afterEach beforeAll afterAll toBe toThrow",
        "Salt State (SLS)" => "file managed pkg installed service running name require watch source",
        "varlink" => "interface method type error string int float bool object",
        "gnuplot" => "plot splot set unset title xlabel ylabel xrange yrange terminal output
            using with lines points linespoints replot",
        "Git Config" => "core user name email remote origin url fetch branch merge push pull
            rebase init defaultBranch autocrlf editor credential helper alias",
        "Git Rebase Todo" => "pick reword edit squash fixup exec break drop label reset merge",
        "SSH Config" => "Host HostName User Port IdentityFile IdentitiesOnly ProxyJump ForwardAgent
            ServerAliveInterval ServerAliveCountMax StrictHostKeyChecking Include",
        "SSHD Config" => "Port ListenAddress HostKey PubkeyAuthentication AuthorizedKeysFile
            PasswordAuthentication PermitRootLogin AllowUsers AllowGroups Subsystem Match Include",
        "Cabal" => "name version license author maintainer synopsis description library executable
            build-depends default-language exposed-modules hs-source-dirs",
        "Javadoc" => "param return throws exception author version see since deprecated link code",
        "NAnt Build File" => "project target property name description depends default value",
        "Crontab" => "SHELL PATH MAILTO reboot hourly daily weekly monthly yearly",
        _ => return None,
    })
}

/// Objetos reconocibles sin resolver tipos. El receptor incluye el punto.
pub(super) fn members(language: &str, receiver: &str) -> &'static str {
    match (language, receiver) {
        ("JavaScript" | "JavaScript (Babel)" | "TypeScript" | "TypeScriptReact"
        | "Vue Component" | "Svelte" | "Astro" | "MDX" | "JSX" | "TSX", name) => match name {
            "console." => "log error warn info debug table trace time timeEnd assert clear",
            "JSON." => "parse stringify",
            "Math." => "round floor ceil abs min max random pow sqrt trunc PI",
            "Object." => "keys entries values assign create freeze hasOwn fromEntries",
            "Array." => "from isArray of",
            "Promise." => "all resolve reject allSettled race any",
            "document." => "querySelector getElementById querySelectorAll createElement body addEventListener title",
            "window." => "location document addEventListener removeEventListener setTimeout requestAnimationFrame",
            "React." => REACT,
            _ => "",
        },
        ("Python", "os.") => "path environ getenv listdir makedirs getcwd walk remove rename",
        ("Python", "path.") => "join exists dirname basename abspath isfile isdir splitext",
        ("Python", "json.") => "loads dumps load dump JSONDecodeError",
        ("Python", "fields.") => "Char Many2one One2many Many2many Selection Boolean Date Datetime Float Integer Text Binary",
        ("Python", "api.") => "depends model onchange constrains model_create_multi depends_context",
        ("Kotlin" | "Java", "Log.") => "d i w e v wtf",
        ("Kotlin", "Modifier.") => "fillMaxSize padding fillMaxWidth height width size background clickable weight align",
        ("Java" | "Kotlin", "System.") => "out err in currentTimeMillis nanoTime getenv getProperty",
        ("C#", "Console.") => "WriteLine ReadLine Write ReadKey Clear Error",
        ("Go", "fmt.") => "Println Printf Sprintf Errorf Print Fprintf Sprint",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::vocabulary;

    fn check(language: &str, path: &str, text: &str, expected: &str, excluded: &str) {
        let words = vocabulary(language, path, text);
        let offered = |term| {
            words
                .iter()
                .flat_map(|s| s.split_whitespace())
                .any(|w| w == term)
        };
        for word in expected.split_whitespace() {
            assert!(offered(word), "{path} no ofrece {word}");
        }
        for word in excluded.split_whitespace() {
            assert!(!offered(word), "{path} ofrece {word} por error");
        }
    }

    #[test]
    fn web_frameworks_share_language_without_assuming_react() {
        check(
            "TypeScript",
            "app.ts",
            "import { signal } from '@angular/core'",
            "ngOnInit interface console",
            "useState ref",
        );
        check(
            "TypeScriptReact",
            "page.tsx",
            "import Link from \"next/link\"",
            "generateMetadata useState interface",
            "onMounted",
        );
        check(
            "JavaScript (Babel)",
            "view.JSX",
            "",
            "useState",
            "interface",
        );
        check(
            "JavaScript",
            "app.js",
            "import { reactive } from 'vue'",
            "computed onMounted",
            "useState",
        );
        check(
            "TypeScript",
            "app.ts",
            "reactive('nextgen'); const x = 'reactor'",
            "interface",
            "useState NextPage",
        );
        check(
            "Vue Component",
            "main.vue",
            "<script lang='ts'><style>",
            "defineProps v-if interface background-color",
            "useState",
        );
        check("Svelte", "main.svelte", "", "$state onMount", "defineProps");
        check(
            "Astro",
            "main.astro",
            "",
            "Astro getStaticPaths",
            "useState",
        );
        check(
            "JavaScript (Babel)",
            "config.json5",
            "",
            "Infinity true",
            "function",
        );
    }

    #[test]
    fn backend_vocabulary_follows_imports_and_templates() {
        check(
            "Python",
            "router.py",
            "from fastapi import APIRouter",
            "Depends HTTPException def",
            "Many2one",
        );
        check(
            "Python",
            "models.py",
            "from django.db import models\nclass Book(models.Model):",
            "CharField ForeignKey",
            "Many2one",
        );
        check(
            "Python",
            "partner.py",
            "from odoo import api, fields, models",
            "Many2one onchange",
            "ForeignKey",
        );
        check(
            "XML",
            "partner.xml",
            "<odoo>",
            "xpath t-foreach",
            "layout_width",
        );
        check(
            "Blade",
            "home.blade.php",
            "",
            "section Controller function",
            "defineProps",
        );
        check(
            "Java",
            "Controller.java",
            "@RestController",
            "RequestMapping",
            "setContentView",
        );
    }

    #[test]
    fn android_and_mobile_vocabulary_is_contextual() {
        check(
            "Kotlin",
            "MainActivity.kt",
            "@Composable",
            "setContent Modifier remember onCreate",
            "compileSdk",
        );
        check(
            "Kotlin",
            r"C:\proyectos\build.gradle.kts",
            "",
            "dependencies compileSdk",
            "remember",
        );
        check("Kotlin", "lib.kt", "", "fun lateinit", "remember Activity");
        check(
            "Java",
            "Screen.java",
            "import android.os.Bundle",
            "onCreate Bundle",
            "remember",
        );
        check(
            "XML",
            "AndroidManifest.xml",
            "",
            "activity uses-permission",
            "xpath",
        );
        check(
            "Dart",
            "main.dart",
            "import 'package:flutter/material.dart'",
            "StatelessWidget build",
            "Activity",
        );
        check("Dart", "lib.dart", "", "Future", "StatelessWidget");
        check(
            "TypeScriptReact",
            "App.tsx",
            "import { Text } from 'react-native'",
            "FlatList useState",
            "div document className",
        );
    }

    #[test]
    fn general_languages_and_auxiliary_files() {
        for (lang, word) in [
            ("Rust", "unwrap_or_default"),
            ("SQL", "SELECT"),
            ("PowerShell", "Get-ChildItem"),
            ("Bourne Again Shell (bash)", "export"),
            ("C++", "unique_ptr"),
            ("Go", "defer"),
            ("Elixir", "defmodule"),
            ("Haskell", "deriving"),
            ("Dockerfile", "ENTRYPOINT"),
        ] {
            check(lang, "", "", word, "useState");
        }
        check(
            "JSON",
            "/app/package.json",
            "",
            "devDependencies",
            "compilerOptions",
        );
        check(
            "TOML",
            r"C:\proyectos\Cargo.toml",
            "",
            "dev-dependencies",
            "build-backend",
        );
        check("YAML", "compose.yaml", "", "volumes", "TargetFramework");
        assert!(vocabulary("Texto", "notes", "import react from 'react'").is_empty());
    }
}
