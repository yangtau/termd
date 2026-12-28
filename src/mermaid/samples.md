## 图表

`mermaid` 代码块直接画成图。流程图：

```mermaid
flowchart TD
    A[打开文件] --> B{有 Mermaid 代码块?}
    B -->|是| C[解析]
    B -->|否| D[按代码显示]
    C --> E[(布局缓存)]
    C --> F([自动布局])
    F --> G[绘制]
    E --> G
    G -.-> A
    style C fill:#4c9f70
```

带子图的流程图：

```mermaid
flowchart LR
  user((User)) --> web
  subgraph frontend [Front end]
    web[Web app] --> api{{API gateway}}
  end
  subgraph backend [Back end]
    direction TB
    auth[Auth service] --> db[(Postgres)]
    orders[Order service] --> db
    orders == publish ==> bus[/Event bus/]
  end
  api --> auth & orders
  bus -. async .-> mail>Mail worker]
```

状态图：

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Loading : open
    state Loading {
        [*] --> Parse
        Parse --> Layout
        Layout --> [*]
    }
    Loading --> Ready : done
    Loading --> Failed : error
    Ready --> Idle : close
    Failed --> Idle : retry
    Ready --> Ready : scroll
    Ready --> [*]
    note right of Failed : shown as code
```

时序图：

```mermaid
sequenceDiagram
    autonumber
    actor U as 用户
    participant T as termd
    participant K as Terminal
    U->>+T: 打开 README.md
    T->>T: parse & layout
    par upload
      T->>K: tiles
    and highlight
      T-->>K: colored tiles
    end
    Note over T,K: 像素只传一次
    loop every 8 ms
        U->>T: scroll
        alt tile is there
            T->>K: place
        else missing
            T-xK: upload
        end
    end
    T-->>-U: done
    Note right of K: fast
```

类图：

```mermaid
classDiagram
    class Animal {
      <<abstract>>
      +String name
      +int age
      +speak() void
    }
    Animal <|-- Duck
    Animal <|-- Fish : is a
    Owner "1" o-- "0..*" Animal : owns
    class Duck { +swim() }
    Fish : -int depth
    Fish ..> Water
```

实体关系图：

```mermaid
erDiagram
    CUSTOMER ||--o{ ORDER : places
    ORDER ||--|{ LINE_ITEM : contains
    PRODUCT |o--o{ LINE_ITEM : "is in"
    CUSTOMER {
      int id PK
      string email UK "login"
    }
    ORDER {
      int id PK
      int customer_id FK
      date created "when it was placed"
    }
```

饼图：

```mermaid
pie showData title Lines of code
  "doc.rs" : 3331
  "viewer.rs" : 1465
  "init.lua" : 1348
  "fonts.rs" : 653
  "其他" : 2800
```

